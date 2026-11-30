use anyhow::{anyhow, bail, Result};
use std::collections::{HashMap, HashSet};
use zeroize::{Zeroize, Zeroizing};

use ucal_core::{
    validate_profile_definition, ProfileDefinition, ProfileEnvironmentVariable, SqliteStore,
    StoredProfile,
};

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

pub trait ProfileSecretStore: Send + Sync {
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
    fn delete_password(&self, profile_id: i64, secret_id: &str) -> Result<(), ProfileSecretError>;
}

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

pub struct ProfileEnvironmentInput {
    pub name: String,
    pub secret_value: Zeroizing<String>,
}

impl ProfileEnvironmentInput {
    pub fn new(name: String) -> Self {
        Self {
            name,
            secret_value: Zeroizing::new(String::new()),
        }
    }

    pub fn clear(&mut self) {
        self.secret_value.zeroize();
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct ProfileSaveOutcome {
    pub profile_id: i64,
    pub cleanup_warning: Option<String>,
}

pub fn save_profile(
    database: &mut SqliteStore,
    keychain: &dyn ProfileSecretStore,
    existing: Option<&StoredProfile>,
    mut definition: ProfileDefinition,
    inputs: &mut [ProfileEnvironmentInput],
) -> Result<ProfileSaveOutcome> {
    let result = save_profile_inner(database, keychain, existing, &mut definition, inputs);
    for input in inputs {
        input.clear();
    }
    result
}

fn save_profile_inner(
    database: &mut SqliteStore,
    keychain: &dyn ProfileSecretStore,
    existing: Option<&StoredProfile>,
    definition: &mut ProfileDefinition,
    inputs: &mut [ProfileEnvironmentInput],
) -> Result<ProfileSaveOutcome> {
    let mut names = HashSet::new();
    let mut environment_variables = Vec::with_capacity(inputs.len());
    let mut pending_writes = Vec::new();

    definition.environment_variables.clear();
    *definition = validate_profile_definition(definition)?;
    for (index, input) in inputs.iter().enumerate() {
        let name = input.name.trim();
        if !is_valid_environment_name(name) {
            bail!("environment variable names must use portable identifier syntax");
        }
        if !names.insert(name.to_ascii_uppercase()) {
            bail!("profile contains duplicate environment variable names");
        }
        let previous = existing.and_then(|profile| {
            profile
                .definition
                .environment_variables
                .iter()
                .find(|variable| variable.name.eq_ignore_ascii_case(name))
        });
        let secret_id = if input.secret_value.is_empty() {
            previous
                .map(|variable| variable.secret_id.clone())
                .ok_or_else(|| {
                    anyhow!("enter a secret value for new environment variable {name}")
                })?
        } else {
            let secret_id = uuid::Uuid::new_v4().to_string();
            pending_writes.push((index, secret_id.clone()));
            secret_id
        };
        environment_variables.push(ProfileEnvironmentVariable {
            name: name.to_string(),
            secret_id,
        });
    }

    let is_new = existing.is_none();
    let profile_id = match existing {
        Some(profile) => profile.id,
        None => database.create_profile(definition)?,
    };

    let mut staged_ids = Vec::with_capacity(pending_writes.len());
    for (_, secret_id) in &pending_writes {
        if let Err(error) = database.track_profile_secret_cleanup(profile_id, secret_id) {
            let _ = rollback_new_secrets(database, keychain, profile_id, &staged_ids, is_new);
            return Err(error);
        }
        staged_ids.push(secret_id.clone());
    }

    for (index, secret_id) in &pending_writes {
        let value = inputs[*index].secret_value.as_str();
        if let Err(error) = keychain.set_password(profile_id, secret_id, value) {
            let cleanup_succeeded =
                rollback_new_secrets(database, keychain, profile_id, &staged_ids, is_new);
            let cleanup_note = if cleanup_succeeded {
                ""
            } else {
                " Some keychain cleanup is pending; retry after the OS keychain is available."
            };
            return Err(anyhow!(
                "could not save a profile secret: {error}.{cleanup_note}"
            ));
        }
    }

    definition.environment_variables = environment_variables;
    if let Err(error) = database.update_profile(profile_id, definition) {
        let cleanup_succeeded =
            rollback_new_secrets(database, keychain, profile_id, &staged_ids, is_new);
        let cleanup_note = if cleanup_succeeded {
            ""
        } else {
            " Some keychain cleanup is pending; retry after the OS keychain is available."
        };
        return Err(anyhow!(
            "could not save profile metadata: {error}.{cleanup_note}"
        ));
    }

    let cleanup_warning = cleanup_pending_secrets(database, keychain, profile_id)
        .err()
        .map(|_| {
            "Profile saved, but old keychain entries could not be removed. Retry save or delete after the OS keychain is available.".to_string()
        });
    Ok(ProfileSaveOutcome {
        profile_id,
        cleanup_warning,
    })
}

fn rollback_new_secrets(
    database: &mut SqliteStore,
    keychain: &dyn ProfileSecretStore,
    profile_id: i64,
    staged_ids: &[String],
    is_new: bool,
) -> bool {
    let active_ids = match database.profile_secret_ids(profile_id) {
        Ok(ids) => ids,
        Err(_) => return false,
    };
    let mut removed = Vec::new();
    let mut succeeded = true;
    for secret_id in staged_ids {
        if active_ids.contains(secret_id) {
            continue;
        }
        match keychain.delete_password(profile_id, secret_id) {
            Ok(()) => removed.push(secret_id.clone()),
            Err(_) => succeeded = false,
        }
    }
    if database
        .clear_profile_secret_cleanup(profile_id, &removed)
        .is_err()
    {
        succeeded = false;
    }
    if is_new
        && succeeded
        && database
            .profile_secret_cleanup_ids(profile_id)
            .is_ok_and(|ids| ids.is_empty())
        && active_ids.is_empty()
        && database.delete_profile(profile_id).is_err()
    {
        succeeded = false;
    }
    succeeded
}

pub fn cleanup_pending_secrets(
    database: &mut SqliteStore,
    keychain: &dyn ProfileSecretStore,
    profile_id: i64,
) -> Result<()> {
    let pending = database.profile_secret_cleanup_ids(profile_id)?;
    let mut removed = Vec::new();
    for secret_id in &pending {
        match keychain.delete_password(profile_id, secret_id) {
            Ok(()) => removed.push(secret_id.clone()),
            Err(error) => {
                database.clear_profile_secret_cleanup(profile_id, &removed)?;
                bail!("could not clean up old profile secrets: {error}");
            }
        }
    }
    database.clear_profile_secret_cleanup(profile_id, &removed)?;
    Ok(())
}

pub fn delete_profile(
    database: &mut SqliteStore,
    keychain: &dyn ProfileSecretStore,
    profile_id: i64,
) -> Result<()> {
    let mut secret_ids = database.profile_secret_ids(profile_id)?;
    secret_ids.extend(database.profile_secret_cleanup_ids(profile_id)?);
    secret_ids.sort();
    secret_ids.dedup();
    for secret_id in &secret_ids {
        keychain
            .delete_password(profile_id, secret_id)
            .map_err(|_| anyhow!("could not delete profile secrets because the OS keychain is unavailable; profile was retained"))?;
    }
    database.clear_profile_secret_cleanup(profile_id, &secret_ids)?;
    database.delete_profile(profile_id)
}

pub fn resolve_profile_environment(
    database: &SqliteStore,
    keychain: &dyn ProfileSecretStore,
    profile: &StoredProfile,
) -> Result<HashMap<String, Zeroizing<String>>> {
    if !database.profile_secret_cleanup_ids(profile.id)?.is_empty() {
        bail!("profile has pending keychain changes; save or delete it before launch");
    }
    let mut environment = HashMap::with_capacity(profile.definition.environment_variables.len());
    let mut names = HashSet::new();
    for variable in &profile.definition.environment_variables {
        if !is_valid_environment_name(&variable.name)
            || !names.insert(variable.name.to_ascii_uppercase())
        {
            bail!("profile contains invalid or duplicate environment variable names");
        }
        let value = match keychain.get_password(profile.id, &variable.secret_id) {
            Ok(value) => value,
            Err(ProfileSecretError::Missing) => {
                bail!(
                    "required profile environment variable {} is missing from the OS keychain; edit the profile to set it again",
                    variable.name
                );
            }
            Err(ProfileSecretError::Unavailable) => {
                bail!(
                    "OS keychain is unavailable; cannot resolve profile environment variable {}",
                    variable.name
                );
            }
        };
        environment.insert(variable.name.clone(), value);
    }
    Ok(environment)
}

fn is_valid_environment_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use ucal_core::ProfileEnvironmentVariable;

    #[derive(Default)]
    struct FakeKeychain {
        values: Mutex<HashMap<(i64, String), String>>,
        fail_set: Mutex<bool>,
        fail_get: Mutex<bool>,
        fail_delete: Mutex<bool>,
    }

    impl ProfileSecretStore for FakeKeychain {
        fn set_password(
            &self,
            profile_id: i64,
            secret_id: &str,
            value: &str,
        ) -> Result<(), ProfileSecretError> {
            if *self.fail_set.lock().unwrap() {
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
            if *self.fail_get.lock().unwrap() {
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
            if *self.fail_delete.lock().unwrap() {
                return Err(ProfileSecretError::Unavailable);
            }
            self.values
                .lock()
                .unwrap()
                .remove(&(profile_id, secret_id.to_string()));
            Ok(())
        }
    }

    fn base_profile(name: &str) -> ProfileDefinition {
        ProfileDefinition {
            name: name.to_string(),
            agent_id: "codex".into(),
            extra_args: Vec::new(),
            project_path: None,
            environment_variables: Vec::new(),
        }
    }

    fn create_with_secret(
        database: &mut SqliteStore,
        keychain: &FakeKeychain,
        name: &str,
        value: &str,
    ) -> StoredProfile {
        let mut inputs = vec![ProfileEnvironmentInput::new("API_TOKEN".into())];
        inputs[0].secret_value = Zeroizing::new(value.to_string());
        let result =
            save_profile(database, keychain, None, base_profile(name), &mut inputs).unwrap();
        assert!(inputs[0].secret_value.is_empty());
        database
            .list_profiles()
            .unwrap()
            .into_iter()
            .find(|profile| profile.id == result.profile_id)
            .unwrap()
    }

    #[test]
    fn secret_values_stay_out_of_profile_metadata_and_resolve_for_launch() {
        let mut database = SqliteStore::open(":memory:").unwrap();
        let keychain = FakeKeychain::default();
        let profile = create_with_secret(&mut database, &keychain, "Review", "not-in-sqlite");
        let metadata = &profile.definition.environment_variables[0];
        assert_eq!(metadata.name, "API_TOKEN");
        assert!(!metadata.secret_id.contains("not-in-sqlite"));
        let resolved = resolve_profile_environment(&database, &keychain, &profile).unwrap();
        assert_eq!(resolved["API_TOKEN"].as_str(), "not-in-sqlite");
        assert_eq!(
            database.profile_secret_cleanup_ids(profile.id).unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn missing_and_unavailable_keychain_entries_block_launch() {
        let mut database = SqliteStore::open(":memory:").unwrap();
        let profile_id = database
            .create_profile(&ProfileDefinition {
                environment_variables: vec![ProfileEnvironmentVariable {
                    name: "API_TOKEN".into(),
                    secret_id: "missing-entry".into(),
                }],
                ..base_profile("Missing")
            })
            .unwrap();
        let profile = database.list_profiles().unwrap().remove(0);
        let keychain = FakeKeychain::default();
        assert!(resolve_profile_environment(&database, &keychain, &profile)
            .unwrap_err()
            .to_string()
            .contains("API_TOKEN is missing"));
        *keychain.fail_get.lock().unwrap() = true;
        assert!(resolve_profile_environment(&database, &keychain, &profile)
            .unwrap_err()
            .to_string()
            .contains("OS keychain is unavailable"));
        assert_eq!(profile.id, profile_id);
    }

    #[test]
    fn blank_existing_secret_input_preserves_the_saved_keychain_reference() {
        let mut database = SqliteStore::open(":memory:").unwrap();
        let keychain = FakeKeychain::default();
        let profile = create_with_secret(&mut database, &keychain, "Review", "existing-secret");
        let original_secret_id = profile.definition.environment_variables[0]
            .secret_id
            .clone();
        let mut inputs = vec![ProfileEnvironmentInput::new("API_TOKEN".into())];
        let outcome = save_profile(
            &mut database,
            &keychain,
            Some(&profile),
            profile.definition.clone(),
            &mut inputs,
        )
        .unwrap();
        assert_eq!(outcome.cleanup_warning, None);
        assert_eq!(
            database.list_profiles().unwrap()[0]
                .definition
                .environment_variables[0]
                .secret_id,
            original_secret_id
        );
        assert_eq!(
            resolve_profile_environment(
                &database,
                &keychain,
                &database.list_profiles().unwrap()[0]
            )
            .unwrap()["API_TOKEN"]
                .as_str(),
            "existing-secret"
        );
    }

    #[test]
    fn update_and_delete_clean_only_the_target_profiles_owned_secrets() {
        let mut database = SqliteStore::open(":memory:").unwrap();
        let keychain = FakeKeychain::default();
        let first = create_with_secret(&mut database, &keychain, "First", "first-secret");
        let second = create_with_secret(&mut database, &keychain, "Second", "second-secret");
        let old_first_id = first.definition.environment_variables[0].secret_id.clone();

        let mut replacement = vec![ProfileEnvironmentInput::new("API_TOKEN".into())];
        replacement[0].secret_value = Zeroizing::new("replacement-secret".into());
        let outcome = save_profile(
            &mut database,
            &keychain,
            Some(&first),
            first.definition.clone(),
            &mut replacement,
        )
        .unwrap();
        assert_eq!(outcome.cleanup_warning, None);
        assert!(!keychain
            .values
            .lock()
            .unwrap()
            .contains_key(&(first.id, old_first_id)));
        assert_eq!(
            resolve_profile_environment(
                &database,
                &keychain,
                &database
                    .list_profiles()
                    .unwrap()
                    .into_iter()
                    .find(|profile| profile.id == first.id)
                    .unwrap()
            )
            .unwrap()["API_TOKEN"]
                .as_str(),
            "replacement-secret"
        );
        assert_eq!(
            resolve_profile_environment(&database, &keychain, &second).unwrap()["API_TOKEN"]
                .as_str(),
            "second-secret"
        );

        let updated_first = database
            .list_profiles()
            .unwrap()
            .into_iter()
            .find(|profile| profile.id == first.id)
            .unwrap();
        save_profile(
            &mut database,
            &keychain,
            Some(&updated_first),
            base_profile("First"),
            &mut [],
        )
        .unwrap();
        assert!(database
            .list_profiles()
            .unwrap()
            .into_iter()
            .find(|profile| profile.id == first.id)
            .unwrap()
            .definition
            .environment_variables
            .is_empty());
        delete_profile(&mut database, &keychain, second.id).unwrap();
        delete_profile(&mut database, &keychain, first.id).unwrap();
        assert!(database.list_profiles().unwrap().is_empty());
        assert!(keychain.values.lock().unwrap().is_empty());
    }

    #[test]
    fn incomplete_keychain_write_is_tracked_and_never_resolved_as_absent() {
        let mut database = SqliteStore::open(":memory:").unwrap();
        let keychain = FakeKeychain::default();
        *keychain.fail_set.lock().unwrap() = true;
        *keychain.fail_delete.lock().unwrap() = true;
        let mut inputs = vec![ProfileEnvironmentInput::new("API_TOKEN".into())];
        inputs[0].secret_value = Zeroizing::new("private-value".into());
        assert!(save_profile(
            &mut database,
            &keychain,
            None,
            base_profile("Incomplete"),
            &mut inputs
        )
        .is_err());
        assert!(inputs[0].secret_value.is_empty());
        let profile = database.list_profiles().unwrap().remove(0);
        assert!(!database
            .profile_secret_cleanup_ids(profile.id)
            .unwrap()
            .is_empty());
        assert!(resolve_profile_environment(&database, &keychain, &profile)
            .unwrap_err()
            .to_string()
            .contains("pending keychain changes"));
    }
}
