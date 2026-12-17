# Kangaroo
#
#   make                 list the targets
#   make run             build and launch the Swift app
#   make run-release     launch the app from the latest staged DMG
#   make check           format, lint and test everything
#
# This branch builds the SwiftUI dashboard in client/ and the Rust engine and
# menu-bar server in server/.
#
# SwiftUI builds require the full Xcode toolchain.

CARGO        ?= cargo
CARGO_MANIFEST := server/Cargo.toml
DEVELOPER_DIR ?= /Applications/Xcode.app/Contents/Developer
SWIFT        := DEVELOPER_DIR="$(DEVELOPER_DIR)" swift
SWIFT_ARGS   := --package-path client --scratch-path "$(CURDIR)/target/swift"
# SwiftPM can stamp the deployment target as the SDK version. AppKit uses the
# linked SDK version to select the appearance of system controls.
SWIFT_PLATFORM = -Xlinker -platform_version -Xlinker macos \
	-Xlinker $(shell /usr/bin/plutil -extract LSMinimumSystemVersion raw client/Info.plist) \
	-Xlinker $(shell DEVELOPER_DIR="$(DEVELOPER_DIR)" xcrun --sdk macosx --show-sdk-version) \
	-Xlinker -rpath -Xlinker @executable_path/../Frameworks
APP_BUNDLE   := target/debug/Kangaroo.app
APP          := $(APP_BUNDLE)/Contents/MacOS/Kangaroo
SERVER       := server/target/debug/kangaroo-server
export RELEASE_DMG ?=

.DEFAULT_GOAL := help
TARGETS := build run run-server server test-swift check alpha-release run-release
.PHONY: help $(TARGETS)

HELP_TARGETS := $(if $(filter help,$(MAKECMDGOALS)),$(filter-out help,$(MAKECMDGOALS)))
ifneq ($(HELP_TARGETS),)
ifneq ($(filter-out $(TARGETS),$(HELP_TARGETS)),)
$(error Unknown target(s) $(filter-out $(TARGETS),$(HELP_TARGETS)))
endif

# With an explicit help goal, skip all build and launch recipes.
$(HELP_TARGETS): help

help:
	@awk -v goals="$(HELP_TARGETS)" 'BEGIN { count = split(goals, requested, " ") } \
		/^[a-zA-Z_-]+:.*## / { \
			target = $$0; sub(/:.*/, "", target); \
			description = $$0; sub(/^.*## /, "", description); \
			descriptions[target] = description; \
		} /^# Params: / { \
			sub(/^# Params: /, "", $$0); params[target] = params[target] "  " $$0 "\n"; \
		} END { \
			for (i = 1; i <= count; i++) { \
				target = requested[i]; \
				printf "make %s\n  %s\n%s", target, descriptions[target], params[target]; \
			} \
		}' "$(firstword $(MAKEFILE_LIST))"

else

help: ## List the targets
	@awk '/^[a-zA-Z_-]+:.*## / && !/^server:/ { \
		target = $$0; sub(/:.*/, "", target); \
		sub(/^.*## /, "", $$0); printf "  \033[36m%-12s\033[0m %s\n", target, $$0; \
	}' "$(firstword $(MAKEFILE_LIST))" | sort
## --- macOS app and Rust server -------------------------------------------

run: build ## Build and launch the desktop app (it starts the server if needed)
# Params: Optional: CARGO (cargo), DEVELOPER_DIR (/Applications/Xcode.app/Contents/Developer)
# Params: Optional: SPARKLE_ARTIFACTS (target/swift/artifacts)
	KANGAROO_ROOT="$(CURDIR)" $(APP)

run-server: server ## Run the menu-bar server in the foreground
# Params: Optional: CARGO
	$(SERVER)

server: ## Build the Rust menu-bar server
# Params: Optional: CARGO
	$(CARGO) build --manifest-path $(CARGO_MANIFEST) -p kangaroo-server

build: server ## Build the SwiftUI app bundle and the Rust menu-bar server
# Params: Optional: CARGO (cargo), DEVELOPER_DIR (/Applications/Xcode.app/Contents/Developer)
# Params: Optional: SPARKLE_ARTIFACTS (target/swift/artifacts)
	$(SWIFT) build $(SWIFT_ARGS) $(SWIFT_PLATFORM)
	DEVELOPER_DIR="$(DEVELOPER_DIR)" sh client/package-app.sh "$$($(SWIFT) build $(SWIFT_ARGS) --show-bin-path)" "$(SERVER)" "$(APP_BUNDLE)"

alpha-release: ## Build and stage a signed private alpha (see client/RELEASING.md)
# Params: Set release variables in the environment or in client/.env.alpha.
# Params: Required: VERSION=<major.minor.patch>, BUILD_NUMBER=<increasing positive integer>
# Params: Required: FEED_URL=<HTTPS appcast URL ending in .xml>, SPARKLE_PUBLIC_KEY=<Ed25519 public key>
# Params: Required: RELEASE_NOTES=<HTML or Markdown file>, SPARKLE_TOOLS=<Sparkle 2.10.1 bin directory>
# Params: Optional: SPARKLE_PRIVATE_KEY_FILE=<key file; defaults to Keychain>
# Params: Optional: CARGO (cargo), DEVELOPER_DIR (/Applications/Xcode.app/Contents/Developer)
# Params: Optional: SPARKLE_ARTIFACTS (target/swift/artifacts)
	DEVELOPER_DIR="$(DEVELOPER_DIR)" CARGO="$(CARGO)" sh client/release-alpha.sh

# Launch outside the repository so the app uses its Application Support workspace.
run-release: ## Launch the latest staged DMG (or set RELEASE_DMG to a specific file)
# Params: Optional: RELEASE_DMG=<DMG path; defaults to the latest staged DMG>
	@set -eu; \
	dmg="$$RELEASE_DMG"; \
	if [ -z "$$dmg" ]; then \
		dmg=$$(printf '%s\n' target/alpha/*/Kangaroo-*.dmg | LC_ALL=C sort -V | tail -n 1); \
		[ -f "$$dmg" ] || { echo "No staged release found. Run make alpha-release or set RELEASE_DMG." >&2; exit 1; }; \
	fi; \
	[ -f "$$dmg" ] || { echo "Release DMG not found at $$dmg" >&2; exit 1; }; \
	mkdir -p "$(CURDIR)/target/alpha-run"; \
	run_dir=$$(mktemp -d "$(CURDIR)/target/alpha-run/Kangaroo.XXXXXX"); \
	mount_point="$$run_dir/mount"; \
	mkdir "$$mount_point"; \
	if ! hdiutil attach "$$dmg" -readonly -nobrowse -quiet -mountpoint "$$mount_point"; then \
		echo "Could not mount $$dmg" >&2; \
		rmdir "$$mount_point" "$$run_dir"; \
		exit 1; \
	fi; \
	trap 'hdiutil detach "$$mount_point" -quiet' EXIT; \
	trap 'exit 1' HUP INT TERM; \
	ditto "$$mount_point/Kangaroo.app" "$$run_dir/Kangaroo.app"; \
	hdiutil detach "$$mount_point" -quiet; \
	trap - EXIT HUP INT TERM; \
	rmdir "$$mount_point"; \
	cd /; \
	open -n "$$run_dir/Kangaroo.app"

check: ## Check Rust formatting and lint, then run Rust and Swift tests
# Params: Optional: CARGO, DEVELOPER_DIR
	$(CARGO) fmt --manifest-path $(CARGO_MANIFEST) --all -- --check
	$(CARGO) clippy --manifest-path $(CARGO_MANIFEST) --all-targets -- -D warnings
	$(CARGO) test --manifest-path $(CARGO_MANIFEST) --all
	$(MAKE) test-swift

test-swift: server ## Test the Swift app against an isolated Rust server
# Params: Optional: CARGO, DEVELOPER_DIR
	KANGAROO_TEST_SERVER="$(CURDIR)/$(SERVER)" $(SWIFT) test $(SWIFT_ARGS) $(SWIFT_PLATFORM)
endif
