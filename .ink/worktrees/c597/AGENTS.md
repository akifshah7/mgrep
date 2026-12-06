# Working in this repo

- Keep everything inside this folder. No files, sample data, scripts or builds in `/tmp` or the home folder. Use `scratch/` (git-ignored) for throwaway files.
- Build into the default `target/` directory only, and run the binary from there. Do not set `CARGO_TARGET_DIR` or copy the binary elsewhere.
- This machine is offline. Build and test with `--offline`; only the crates in `Cargo.lock` are available.
- Rust 1.75.
- Do not read files outside this folder, including saved command output under `~/.local`. If output was cut off, run the command again with less output (`| head`, `| tail`, `| grep`).
