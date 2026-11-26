# Cleaning target

After a task that rebuilt a lot, remove only the build artifacts that are no
longer used, so `target/` doesn't keep growing. Never `cargo clean` or empty
`target/`: what's still in use is the build cache, and removing it makes the
next build start from scratch.

- **Find what's still needed:** run the usual commands (`cargo build`,
  `cargo test --workspace --no-run`, `cargo clippy --workspace --all-targets
  --all-features`, any per-feature builds) with `--message-format=json`.
  Every unit they list, fresh or rebuilt, is needed; its hash is the 16-hex
  suffix of its file names.
- **Delete the rest:** entries in `target/debug/{deps,build,.fingerprint,examples}`
  with any other hash, and leftover `rmeta*` temp files. In
  `target/debug/incremental`, keep the newest session folder of each crate and
  delete the older ones.
- **Check:** a plain `cargo build` afterwards should rebuild little or
  nothing. Report the size before and after.
- Also delete build folders you made in scratch directories.
