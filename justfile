# This machine's own settings, never committed: `MODLOBBY_DEV_SIGNING_IDENTITY`
# (see scripts/dev-runner.ts).
set dotenv-load

# A release younger than this is not offered as a bump: a hijacked one is
# usually caught within days.
min_release_age_days := "7"

# `just dev --no-watch` keeps Rust edits from restarting the lobby.
dev *args:
	-MISE_MINIMUM_RELEASE_AGE={{min_release_age_days}}d mise outdated --bump
	-bun scripts/action-pins.ts {{min_release_age_days}}
	(cd app && bun run dev {{args}})

fmt: format
format:
	(cd app && bun run fmt)
	cargo fmt --all

# Once per clone: `git commit` then formats what it commits (.githooks/pre-commit)
# and `git push` runs `just check` first (.githooks/pre-push).
hooks:
	git config core.hooksPath .githooks

# What CI checks, in CI's order.
check:
	cargo fmt --all --check
	cargo test --workspace
	just bindings
	git diff --exit-code app/src/ipc/bindings
	(cd app && bun run check)
	(cd app && bun run audit)

# Unsigned: the .sig beside a bundle is only read by the updater, which only
# ever fetches release.yml's bundles, and signing would need that workflow's
# private key. Without this override a keyless build dies after bundling.
# A production bundle for this platform, in target/release/bundle.
build:
	(cd app && bun run build --config '{"bundle":{"createUpdaterArtifacts":false}}')

# An ordinary `cargo test` writes the bindings to a throwaway instead; see
# `.cargo/config.toml`. The path below is absolute because each crate's tests
# run with that crate as their working directory.
# Regenerates the TypeScript bindings into the repo, in the house style.
bindings:
	TS_RS_EXPORT_DIR="{{justfile_directory()}}/app/src/ipc/bindings" cargo test --workspace export_bindings
	(cd app && bunx biome format --write src/ipc/bindings)
