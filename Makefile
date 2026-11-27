.PHONY: dev build run test test-core test-app test-scripts lint fmt installer measure release clean

# Use Git Bash for the scripts. From PowerShell, plain "bash" is WSL's bash, where git
# has no Windows credentials (a push then asks for user/password and fails).
GIT_BASH := $(wildcard C:/Program?Files/Git/bin/bash.exe)
BASH := $(if $(GIT_BASH),"$(GIT_BASH)",bash)

# Version used by `make installer` (CI passes the tag's version).
VERSION ?= 0.0.0

# Run the app in debug mode
dev:
	cargo run -p sweetpad-app

# Build the release exe (target/release/sweetpad.exe)
build:
	cargo build --release -p sweetpad-app

# Build and open the release exe
run: build
	./target/release/sweetpad.exe

# Run all tests
test: test-core test-app test-scripts

# Core logic tests (no GPUI)
test-core:
	cargo test -p sweetpad-core

# App tests (GPUI views and flows) and xtask tests
test-app:
	cargo test -p sweetpad-app -p xtask

# Release script tests (throwaway repos, no network)
test-scripts:
	@if [ -f scripts/release_test.sh ]; then $(BASH) scripts/release_test.sh; else echo "no release script tests yet"; fi

# Format check and clippy
lint:
	cargo fmt --all --check
	cargo clippy --workspace --all-targets -- -D warnings

# Format the code
fmt:
	cargo fmt --all

# Build the NSIS installer from the release exe (needs makensis on PATH)
installer: build
	@command -v makensis >/dev/null || { echo "makensis not found: install NSIS (https://nsis.sourceforge.io) or use CI"; exit 1; }
	mkdir -p dist-release
	makensis -DVERSION=$(VERSION) -DSRC_EXE=target\release\sweetpad.exe -DOUT_FILE=dist-release\sweetpad-$(VERSION)-windows-amd64-setup.exe installer\sweetpad.nsi

# Measure time to first frame of the release exe
measure: build
	powershell -ExecutionPolicy Bypass -File scripts/measure-startup.ps1

# Tag and push the next version; CI builds the installer and publishes the release.
#   make release            next patch
#   make release V=minor    or V=major, or V=1.2.0
release:
	$(BASH) scripts/release.sh $(V)

# Remove build artifacts
clean:
	cargo clean
	rm -rf dist-release
