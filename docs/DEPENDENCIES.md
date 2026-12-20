# Dependency notice review

Use Python 3.11 or newer from the repository root. The review script reads lockfiles and the local Cargo archive cache without downloading, unpacking to disk, building or installing dependencies. No package manager needs to run.

```sh
mkdir -p build
python3 -I scripts/dependency-notices.py > build/dependencies.json
```

The JSON includes a row per dependency and scope, a total and a count of metadata issues. A missing expression appears as `null` with a reason in `review`. Use `--strict` to exit with status 1 after emitting the same report if any row needs metadata review. A normal run can succeed with unresolved entries. Check the command's exit status before consuming the report.

## Scope and reproducibility

- **desktop-npm** reads the desktop version 3 npm lockfile, excluding the application root and entries marked development-only. Optional or peer packages can appear even if the frontend build removes them.
- **desktop-cargo** and **mcp-cargo** read both Rust lockfiles, excluding their application roots. Cargo lockfiles omit licenses. The script verifies each cached crates.io archive against the lockfile SHA-256 before reading its packaged Cargo.toml. It checks `$CARGO_HOME/registry/cache` or the default `~/.cargo/registry/cache`. Uncached archives and other source types require review.
- Results are sorted, with no timestamps or machine paths. Use the same source revision, lockfiles and cache contents to reproduce a report. Independently review a release against a complete cache. Building for one platform often leaves other targets absent.
- The inventory includes Rust build, development and platform-specific packages. Shared dependencies appear in both scopes. Entry counts do not measure the number of components distributed in an installer.

## Interpreting the report

The source archive contains project code, manifests and lockfiles. Dependencies download during a build. Review missing declarations and slash-separated expressions against the corresponding upstream package. A null `review` field means the script recognized the tokens. It does not settle licensing or redistribution requirements.

For a binary distribution, inspect the actual bundle, including fonts, native libraries and installer resources. The JSON inventory does not contain license texts. Keep the applicable third-party notices alongside LICENSE and NOTICE.
