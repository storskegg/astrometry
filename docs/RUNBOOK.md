# Working on astrometry by hand

How to set up, test, refresh the data and release. If this page and the code disagree, the code is right: fix the page.

Every task is a `cargo` command. There are no shell scripts, no server and no secrets in this repository.

## 1. What this is

One repository, one version, one tag, for four crates:

| Folder | Crate | What it is |
|---|---|---|
| `.` | `astrometry` | Positions of the Sun, Moon and planets, and time |
| `horae/` | `horae` | Traditional astrology, on top of astrometry |
| `renpet/` | `renpet` | The ancient Egyptian civil calendar and hours |
| `xtask/` | `xtask` | The tasks on this page. Never released |

`xtask/swiss` is a fifth, outside the workspace. It is built only to make reference numbers (section 3).

The crates aren't on crates.io. Programs take them from GitHub at an exact tag, so **a release is a tag on `main`** and nothing else: no download, no
GitHub release page.

## 2. Setting up

| You need | Check it with | Known to work |
|---|---|---|
| Rust, stable, through rustup | `rustc --version` | 1.99.1 |
| The oldest Rust we support | `rustup toolchain list` shows a line starting `1.99` | 1.99 |
| Targets for the browser, iOS and Android | `rustup target list --installed` | the five below |
| `curl`, `tar`, `shasum` | on every Mac, in `/usr/bin` | curl 8.7.1 |
| A C compiler, only for the Swiss Ephemeris' numbers | `cc --version` | Xcode's command line tools |
| `gh`, signed in, to start and watch the tests on GitHub | `gh auth status` | |

```bash
rustup toolchain install 1.99
```

```bash
rustup target add wasm32-unknown-unknown aarch64-apple-ios aarch64-apple-ios-sim aarch64-linux-android x86_64-linux-android
```

Then, from the top of the repository, this must pass:

```bash
cargo test --workspace --all-features --locked
```

The first build downloads the crates in `Cargo.lock`. After that the tests need no network.

## 3. Daily work

### Checks

| What | Command |
|---|---|
| Format the code | `cargo fmt --all` |
| Lint | `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` |
| Every test | `cargo test --workspace --all-features --locked` |
| One crate | `cargo test -p horae --all-features --locked` |
| Try it | `cargo run --example sun` |
| **Everything the tests on GitHub check, except Linux and Windows** | `cargo xtask check` |

`cargo xtask check` empties `target/` first and again at the end, so it always builds from nothing. That took under four minutes on an
Apple silicon Mac. It ends with exit code 0, or with
`xtask: check failed at "…"`, which names the step.

Some tests need JPL's full `de440.bsp` (about 120 MB) and pass without doing anything if `ASTROMETRY_DE440` isn't set. That's normal. To run them too:

```bash
ASTROMETRY_DE440=/path/to/de440.bsp cargo test --workspace --all-features --locked
```

### The Earth rotation data

The Earth's rotation can't be computed far ahead, so `data/` holds measurements and a year of predictions. Refresh them before a release:

```bash
cargo xtask fixtures usno
```

It downloads three files from the IERS and USNO, keeps them in `local/usno/` (not committed) and rewrites `data/iers-ut1-utc.tsv`,
`data/usno-tt-ut1.tsv` and `data/iers-bulletin-a.tsv`. Then compare every row with the files it kept:

```bash
cargo xtask check-usno
```

It must exit with 0. Read `git diff data/` too: about as many days as have passed since the last refresh should have changed from
predicted (`P`) to observed (`I`), the predictions should have moved by hundredths of a second at most, and the last date should be later than
before. Anything bigger needs an explanation before it's committed.

If a source can't be reached, `data/` may be left half refreshed. Put it back first:

```bash
git restore data/
```

Then release without the refresh and say so in the release notes. The predictions in the crate then reach a year past the last refresh, not a
year from today.

### Other reference data

**Don't refresh these as a matter of routine.** They are what the tests measure the crates against, so a change needs a reason, and the diff has to be
understood row by row.

| Command | What it makes |
|---|---|
| `cargo xtask fixtures PART` | One part. An unknown name prints the list |
| `cargo xtask fixtures` | Every part. Hundreds of requests to JPL, and large downloads |
| `cargo xtask fixtures de440` | Downloads `de440.bsp` to `local/jpl/`, rebuilds both built-in files and the reference file, runs every test against the full file, then deletes the download |
| `cargo xtask fixtures swisseph`, `houses`, `declinations` or `stars` | The Swiss Ephemeris' numbers. Builds its C source under `target/swisseph` and deletes it afterwards |
| `cargo xtask de440`, `cargo xtask outer` | The built-in files, from a `de440.bsp` you already have |

**The Swiss Ephemeris is AGPL-3.0.** Only its numbers may be committed, never its source or its data files.

### A change others will notice

- **An API is deprecated before it's removed:** mark the old item, name its replacement, and remove it no sooner than four weeks later, in a release whose
  notes say "Breaking:".
- **`horae/tests/contract.rs` and `renpet/tests/contract.rs`** pin the names, the orders and the serialized shapes that programs depend on. If one of them fails, the
  change breaks somebody. Don't adjust the test to make it pass.
- **New data** needs its source and licence in `NOTICE.md`.
- **This repository is public,** and so is every commit message and branch.

## 4. Releasing, start to finish

Versions are `YYYY.WW.PATCH`: the ISO year and week, then a count from 0 within that week, with no leading zeros. The README explains it.

1. **Refresh the Earth rotation data** (section 3) and commit it.
2. **Get the tags.** The next step counts them, so an old list gives a number that's already taken:

   ```bash
   git fetch --tags
   ```

3. **Look at the number,** then write it:

   ```bash
   cargo xtask version
   ```

   ```bash
   cargo xtask version --write
   ```

   This changes the three `Cargo.toml` files, the versions in `README.md` and `renpet/README.md`, and `Cargo.lock`. It uses
   today's date in UTC. For another day, add it: `cargo xtask version 2026-12-28 --write`.
4. **Run everything:** `cargo xtask check`.
5. **Commit.** The commit message is the release notes: the version and a summary in the first line, then what changed, crate by crate. Say whether an API, a result or a
   serialized shape changed, even when none did.
6. **Get the tests on GitHub to pass,** Linux and Windows included. On a branch you start them yourself:

   ```bash
   gh workflow run tests.yml --ref <branch>
   ```

   ```bash
   gh run list --workflow tests.yml --limit 3
   ```

7. **Bring it to `main`** and push. The tests start by themselves, unless only `.md` files changed. Wait until they pass on this exact commit.
8. **Tag that commit and push the tag.** `<COMMIT>` is the one from step 7; naming it makes sure the tag can't land on another:

   ```bash
   git tag -a v<VERSION> -m v<VERSION> <COMMIT>
   ```

   ```bash
   git push origin v<VERSION>
   ```

9. **Check the tag** from outside. It must print the tag, and a second line ending in `^{}` with the commit from step 7:

   ```bash
   git ls-remote --tags https://github.com/storskegg/astrometry "v<VERSION>*"
   ```

Programs then take the crates at the new tag. A program that uses more than one of them must take all at the same tag, or Cargo builds astrometry twice.

## 5. When a release is bad

**Never delete or move a tag.** Programs have it in their lock files, and it must always mean the same code.

- **Programs that already took it** go back by naming the tag before it.
- **Here:** undo the change with `git revert <commit>`, then release again (section 4). The new version gets the next number.
- **A number that was tagged by mistake** stays used. Take the next one.

## 6. Errors, and what to do

| You see | What to do |
|---|---|
| `the MSRV toolchain is missing` or `target … is missing` | Run the `rustup` command in the message |
| `check failed at "fmt"` | `cargo fmt --all`, then run the check again |
| `check failed at "MSRV 1.99"` | The code, or a new dependency, needs a newer Rust. Change that. Raising the oldest Rust we support is a decision of its own |
| `cannot update the lock file … because --locked was passed` | A `Cargo.toml` changed and `Cargo.lock` didn't. Run `cargo check --workspace`, then look at the change in `Cargo.lock` before you commit it |
| `expected exactly one line starting …` from `version --write` | A `Cargo.toml` or the README no longer has the line it looks for. Put the line back, or change `xtask/src/version.rs` |
| `version` prints a number that's already used | `git fetch --tags`, then again |
| `check-usno` lists differences | Don't commit the data. Run `cargo xtask fixtures usno` again. If they're still there, a source changed its format: compare `local/usno/` with `xtask/src/fixtures.rs` |
| `check-usno` can't find a file | `local/usno/` is only there after `cargo xtask fixtures usno`, in that checkout |
| `NOTE: de440.bsp's SHA-256 differs from the recorded one` | JPL changed the file. Find out why before you change the recorded hashes in `xtask/src/de440.rs` and the README |
| A download's SHA-256 doesn't match the pinned one | Don't change the pin to make it pass. Compare the new file with the old source first |

## 7. The tasks

`cargo xtask help` prints this list with more detail.

| Task | Changes files? | Network? |
|---|---|---|
| `cargo xtask check` | Empties `target/` | No |
| `cargo xtask check-usno [DIR]` | No | No |
| `cargo xtask version [DATE]` | No | No |
| `cargo xtask version [DATE] --write` | The manifests, both READMEs and `Cargo.lock` | No |
| `cargo xtask fixtures [PART...]` | `data/` and `tests/data/` | Yes |
| `cargo xtask de440`, `cargo xtask outer` | The built-in files in `data/` | No |

All of them can be run again safely. What they change is under version control, so `git diff` shows it and `git restore <file>` undoes it.

## 8. Secrets

There are none. The tests need no key, and nothing is signed. Pushing to `main` and pushing a tag need write access to the repository on GitHub.
