# Running Zenocast Locally During Development

Zenocast provides a fast, local dev loop that builds and runs the application directly from the target directory with no installer required. Tracing logs are printed directly to the console and saved to rotating log files under `target/dev-logs/`.

## The One Command

To build and run Zenocast in debug mode with live logs:

```powershell
.\scripts\dev-run.ps1
```

## Options

- **Release mode** (for performance testing / profiling without installer overhead):
  ```powershell
  .\scripts\dev-run.ps1 -Release
  ```

- **Clean build** (blows away `target/` first for a fresh compilation):
  ```powershell
  .\scripts\dev-run.ps1 -Clean
  ```

- **Clean + Release**:
  ```powershell
  .\scripts\dev-run.ps1 -Clean -Release
  ```

## Auto-Rebuild Watcher

For continuous development, launch the auto-rebuilder which polls for Rust source changes and relaunches the app:

```powershell
.\scripts\dev-watch.ps1
```

## Developer Overrides (`dev.toml`)

You can create a `dev.toml` file in the project root (git-ignored) by copying `dev.toml.example`:

```powershell
Copy-Item dev.toml.example dev.toml
```

Available options:
- `license_pubkey = "<64 hex>"`: public key of a development license authority, compiled
  into dev builds (`ZENOCAST_LICENSE_PUBKEY`).
- `default_project = "path/to/project.arxproj"`: opens the project on startup.

## Licensing in development

Recording and streaming need an activated license, exactly like a customer build. Use a
separate development authority (never the production key):

```bash
# once: create a dev signing seed and note the printed public key
cargo run -p zeno-license --features issuer --bin zenocast-license -- keygen ~/.zenocast-dev-seed
# build/run the app with that public key
export ZENOCAST_LICENSE_PUBKEY=<printed hex>
cargo run -p zeno-app
# issue a key and an offline activation file for this machine
#   (Device ID: Settings > License > copy)
cargo run -p zeno-license --features issuer --bin zenocast-license -- issue ~/.zenocast-dev-seed me studio
cargo run -p zeno-license --features issuer --bin zenocast-license -- certify ~/.zenocast-dev-seed <key> <device-id> > dev-activation.json
```

Then Settings > License > **Import activation file…**.
