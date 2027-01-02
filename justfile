# Docent task runner. `just check` runs the same gates as CI.

# List recipes
default:
    @just --list

# Run every gate CI runs
check: node-version fmt clippy test ui-lint ui-typecheck ui-test

# The running Node is the version .nvmrc pins
node-version:
    #!/bin/sh
    pinned="v$(cat .nvmrc)"
    running="$(node --version || echo none)"
    if [ "$running" != "$pinned" ]; then
        echo "This repo needs Node $pinned (from .nvmrc), but found $running. With nvm, run: nvm install" >&2
        exit 1
    fi

# Rust formatting
fmt:
    cargo fmt --all --check

# Rust lints, warnings are errors
clippy:
    cargo clippy --workspace --all-targets -- -D warnings

# Rust tests
test:
    cargo test --workspace

# UI lint
ui-lint:
    pnpm --filter docent-ui lint

# UI typecheck
ui-typecheck:
    pnpm --filter docent-ui typecheck

# UI tests
ui-test:
    pnpm --filter docent-ui test

# Build the release app without an installer
build:
    pnpm tauri build --no-bundle

# Install dependencies
setup:
    pnpm install --frozen-lockfile

# Run the app with hot reload
dev:
    pnpm tauri dev

# Install the headless browser that demos use (once)
demo-setup:
    pnpm --filter docent-ui demo-setup

# Save screenshots of a demo in ui/demos/, which git ignores, to target/demos/<name>/
demo name:
    pnpm --filter docent-ui demo {{quote(name)}}
