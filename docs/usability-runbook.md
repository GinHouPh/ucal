# UCAL timed usability run — runbook

Checklist item **G8 [D]**. This run needs a human; everything else about it is
fixed here so the results are comparable across participants and across
versions. One participant, one machine, one 45-minute block.

## Setup (participant machine, before they sit down)

1. Install the release you are testing (MSI on Windows, .deb on Linux, or the
   platform zip). Note the version (`ucal-app` → Settings tab shows it, or
   `git describe`).
2. Make sure the machine has at least two git repositories with a `README.md`
   in the root (any two, empty history is fine).
3. Have one CLI agent installed and on PATH (any of the five UCAL supports).
4. Close other apps. Full-screen recording **optional** — the session notes
   below are the record, not the video.
5. Fresh profile: back up and clear `%LOCALAPPDATA%\ucal` (Windows) or
   `~/.local/share/ucal` (Linux) so the run starts from first launch.

## Script to read to the participant (verbatim)

> "UCAL launches command-line coding agents in terminals and keeps an eye on
> them. Your tasks are below. Think out loud the whole time. If you can't
> finish something, say so and move on — that is useful too. I can't help
> until the run ends."

Hand them the task sheet printed from the next section. Start a stopwatch.
**Do not help after the clock starts.**

## Task sheet (hand out printed)

Times are targets, not limits. Record the actual time per task.

| # | Task | Target |
|---|------|--------|
| 1 | Launch UCAL and add a project that points at the first git repo. | 4 min |
| 2 | Launch a session on that project with the agent you have installed. | 3 min |
| 3 | Ask the agent (by typing in its terminal) to read the repo's README and summarise it in one line. Wait for it to finish. | 5 min |
| 4 | Find out which sessions are running and what state each is in, without leaving the app. | 2 min |
| 5 | Give that project a profile that sets one environment variable, then relaunch the session using it. | 5 min |
| 6 | Put two terminal panes side by side and broadcast one line of text into both. (Second session may need launching on the second repo.) | 6 min |
| 7 | Stop both sessions and delete the profile you made. | 3 min |

Stop the clock when task 7 is done or abandoned.

## Recording sheet (facilitator fills)

```
Participant: _____        Date: _____        Version: _____

Task 1: done/abandoned  time ___:___  notable: ______________________
Task 2: done/abandoned  time ___:___  notable: ______________________
Task 3: done/abandoned  time ___:___  notable: ______________________
Task 4: done/abandoned  time ___:___  notable: ______________________
Task 5: done/abandoned  time ___:___  notable: ______________________
Task 6: done/abandoned  time ___:___  notable: ______________________
Task 7: done/abandoned  time ___:___  notable: ______________________

Places the participant paused >10 s without acting (quote what they said):
1. ________________________________________________________________
2. ________________________________________________________________
3. ________________________________________________________________

Anything they did that worked but in a different way than the design
intended: ________________________________________________________
```

## After the run — facilitator analysis (30 min)

1. Any task `abandoned` or taking more than **2× target** is a defect. Write
   it up in `docs/ux-visual/problems.md` with the task number, what the
   participant did, and what they expected.
2. The three "paused >10 s" notes are UX friction candidates; triage them the
   same way as visual-audit findings.
3. Tasks 4 and 5 are the checklist's own success criteria: if a participant
   cannot state session status or reuse a profile, those are product defects,
   not user error.
4. File the filled recording sheet at `docs/usability/run-<date>.md` and tick
   G8 in `docs/execution.md` with a pointer to it.
