# Contributing to NightFoll

Thank you for wanting to help. Small fixes are as welcome as big ideas.

## Before you start

- For anything larger than a small fix, open an issue first, so that nobody does the same work twice.
- By sending a pull request you agree to the [contributor licence agreement](CONTRIBUTOR_LICENSE.md). It is short: your work stays yours, and it is
  shared under the MIT License like the rest of the project.

## How to send a change

1. Fork the repository and make a branch from `main`.
2. Make one change at a time and add a test that fails without it.
3. Run the checks:

   ```bash
   python3 scripts/check_style.py
   (cd agent && cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace)
   (cd exec/mac && swift test)      # on a Mac, when you changed something there
   ```

4. Open a pull request that says what was wrong, what you changed and how you checked it.

## What fits the project

- **General fixes.** A rule for one website or one app is a last resort. Ask what kind of mistake it was and fix the kind.
- **Models propose, code decides.** Anything that changes something on the user's computer needs a check that has a test.
- **Honest numbers.** If a change touches how requests are understood, show results from `evals/` before and after, also when they got worse.
- **Nothing private.** No recordings, screenshots, names or messages of real people, and no keys. Make up the names in tests.
- **Text style.** Plain sentences, no long dashes, no spaces at the end of a line, one newline at the end of a file.

## Reporting a problem

Say what you said to NightFoll, what it did and what you expected. The system and the app that was in front help a lot.
Please leave out anything private before you paste a log.
