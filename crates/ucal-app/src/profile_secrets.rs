//! Profile secrets live in the OS keychain, never in the database.
//!
//! Restored from the pre-port application (`HEAD`) and trimmed to the live
//! engine's needs: read the environment a profile declares, write or delete one
//! value, and fail loudly when the keychain is missing rather than launching a
//! process with half of its environment.

use std::collections::HashMap;
use zeroize::Zeroizing;

use ucal_core::ProfileEnvironmentVariable;

const KEYRING_SERVICE_PREFIX: &str = "com.ginhouph.ucal.profile";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileSecretError {
    Missing,
    Unavailable,
}

impl std::fmt::Display for ProfileSecretError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => formatter.write_str("required entry is missing"),
            Self::Unavailable => {
                formatter.write_str("OS keychain is unavailable or access was denied")
            }
        }
    }
}

/// Keychain access for one platform, injectable so tests never touch the OS.
///
/// Launches only read; the write half is the contract the profile editor uses
/// when it starts collecting secrets, and it is exercised by the tests here.
pub trait ProfileSecretStore: Send + Sync {
    #[allow(dead_code)]
    fn set_password(
        &self,
        profile_id: i64,
        secret_id: &str,
        value: &str,
    ) -> Result<(), ProfileSecretError>;
    fn get_password(
        &self,
        profile_id: i64,
        secret_id: &str,
    ) -> Result<Zeroizing<String>, ProfileSecretError>;
    #[allow(dead_code)]
    fn delete_password(&self, profile_id: i64, secret_id: &str) -> Result<(), ProfileSecretError>;
}

/// The platform keychain (Credential Manager, Keychain, Secret Service).
#[derive(Default)]
pub struct OsKeychainProfileSecretStore;

impl OsKeychainProfileSecretStore {
    fn entry(profile_id: i64, secret_id: &str) -> Result<keyring::Entry, ProfileSecretError> {
        let service = format!("{KEYRING_SERVICE_PREFIX}.{profile_id}");
        keyring::Entry::new(&service, secret_id).map_err(|_| ProfileSecretError::Unavailable)
    }
}

impl ProfileSecretStore for OsKeychainProfileSecretStore {
    fn set_password(
        &self,
        profile_id: i64,
        secret_id: &str,
        value: &str,
    ) -> Result<(), ProfileSecretError> {
        Self::entry(profile_id, secret_id)?
            .set_password(value)
            .map_err(|_| ProfileSecretError::Unavailable)
    }

    fn get_password(
        &self,
        profile_id: i64,
        secret_id: &str,
    ) -> Result<Zeroizing<String>, ProfileSecretError> {
        match Self::entry(profile_id, secret_id)?.get_password() {
            Ok(value) => Ok(Zeroizing::new(value)),
            Err(keyring::Error::NoEntry) => Err(ProfileSecretError::Missing),
            Err(_) => Err(ProfileSecretError::Unavailable),
        }
    }

    fn delete_password(&self, profile_id: i64, secret_id: &str) -> Result<(), ProfileSecretError> {
        match Self::entry(profile_id, secret_id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err(ProfileSecretError::Unavailable),
        }
    }
}

/// Environment for one launch. Every declared variable must resolve: a partial
/// environment would start the agent with credentials that silently do not work.
pub fn resolve_environment(
    store: &dyn ProfileSecretStore,
    profile_id: i64,
    variables: &[ProfileEnvironmentVariable],
) -> Result<HashMap<String, Zeroizing<String>>, String> {
    let mut environment = HashMap::with_capacity(variables.len());
    for variable in variables {
        match store.get_password(profile_id, &variable.secret_id) {
            Ok(value) => {
                environment.insert(variable.name.clone(), value);
            }
            Err(ProfileSecretError::Missing) => {
                return Err(format!(
                    "the keychain has no value for {} (add it again in this profile)",
                    variable.name
                ));
            }
            Err(ProfileSecretError::Unavailable) => {
                return Err(format!(
                    "the OS keychain is unavailable, so {} cannot be read",
                    variable.name
                ));
            }
        }
    }
    Ok(environment)
}

/// Stores one value under an existing secret id.
#[allow(dead_code)]
pub fn store_secret(
    store: &dyn ProfileSecretStore,
    profile_id: i64,
    secret_id: &str,
    value: &str,
) -> Result<(), String> {
    store
        .set_password(profile_id, secret_id, value)
        .map_err(|error| format!("could not save a profile secret: {error}"))
}

#[allow(dead_code)]
pub fn forget_secret(
    store: &dyn ProfileSecretStore,
    profile_id: i64,
    secret_id: &str,
) -> Result<(), String> {
    store
        .delete_password(profile_id, secret_id)
        .map_err(|error| format!("could not remove a profile secret: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeKeychain {
        values: Mutex<HashMap<(i64, String), String>>,
        unavailable: bool,
    }

    impl ProfileSecretStore for FakeKeychain {
        fn set_password(
            &self,
            profile_id: i64,
            secret_id: &str,
            value: &str,
        ) -> Result<(), ProfileSecretError> {
            if self.unavailable {
                return Err(ProfileSecretError::Unavailable);
            }
            self.values
                .lock()
                .unwrap()
                .insert((profile_id, secret_id.to_string()), value.to_string());
            Ok(())
        }

        fn get_password(
            &self,
            profile_id: i64,
            secret_id: &str,
        ) -> Result<Zeroizing<String>, ProfileSecretError> {
            if self.unavailable {
                return Err(ProfileSecretError::Unavailable);
            }
            self.values
                .lock()
                .unwrap()
                .get(&(profile_id, secret_id.to_string()))
                .cloned()
                .map(Zeroizing::new)
                .ok_or(ProfileSecretError::Missing)
        }

        fn delete_password(
            &self,
            profile_id: i64,
            secret_id: &str,
        ) -> Result<(), ProfileSecretError> {
            self.values
                .lock()
                .unwrap()
                .remove(&(profile_id, secret_id.to_string()));
            Ok(())
        }
    }

    fn variables(names: &[&str]) -> Vec<ProfileEnvironmentVariable> {
        names
            .iter()
            .map(|name| ProfileEnvironmentVariable {
                name: (*name).to_string(),
                secret_id: format!("secret-{name}"),
            })
            .collect()
    }

    #[test]
    fn a_complete_profile_resolves_its_environment() {
        let keychain = FakeKeychain::default();
        store_secret(&keychain, 7, "secret-TOKEN", "s3cret").unwrap();
        let environment = resolve_environment(&keychain, 7, &variables(&["TOKEN"])).unwrap();
        assert_eq!(environment.get("TOKEN").unwrap().as_str(), "s3cret");
    }

    #[test]
    fn a_missing_secret_refuses_the_launch_instead_of_partial_environment() {
        let keychain = FakeKeychain::default();
        store_secret(&keychain, 7, "secret-TOKEN", "s3cret").unwrap();
        let error = resolve_environment(&keychain, 7, &variables(&["TOKEN", "MISSING"]))
            .expect_err("a partial environment must not be returned");
        assert!(error.contains("MISSING"), "{error}");
    }

    #[test]
    fn an_unavailable_keychain_says_so() {
        let keychain = FakeKeychain {
            unavailable: true,
            ..FakeKeychain::default()
        };
        let error = resolve_environment(&keychain, 1, &variables(&["TOKEN"])).unwrap_err();
        assert!(error.contains("keychain is unavailable"), "{error}");
    }

    #[test]
    fn secrets_are_scoped_to_one_profile() {
        let keychain = FakeKeychain::default();
        store_secret(&keychain, 1, "secret-TOKEN", "one").unwrap();
        store_secret(&keychain, 2, "secret-TOKEN", "two").unwrap();
        let first = resolve_environment(&keychain, 1, &variables(&["TOKEN"])).unwrap();
        let second = resolve_environment(&keychain, 2, &variables(&["TOKEN"])).unwrap();
        assert_eq!(first.get("TOKEN").unwrap().as_str(), "one");
        assert_eq!(second.get("TOKEN").unwrap().as_str(), "two");
        forget_secret(&keychain, 1, "secret-TOKEN").unwrap();
        assert!(resolve_environment(&keychain, 1, &variables(&["TOKEN"])).is_err());
        assert!(resolve_environment(&keychain, 2, &variables(&["TOKEN"])).is_ok());
        let keys: HashSet<_> = keychain.values.lock().unwrap().keys().cloned().collect();
        assert_eq!(keys.len(), 1);
    }

    #[test]
    fn profiles_with_no_variables_need_no_keychain() {
        let keychain = FakeKeychain {
            unavailable: true,
            ..FakeKeychain::default()
        };
        let environment = resolve_environment(&keychain, 3, &[]).unwrap();
        assert!(environment.is_empty());
    }
}
