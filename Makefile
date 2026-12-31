# Lanista — single entry point for building and testing.
# Run `make help` for the list of targets. See PLAN.md §4 for the test levels.

SHELL := /bin/bash
.DEFAULT_GOAL := help

VERSION   ?= $(shell git describe --tags --always --dirty 2>/dev/null || echo dev)
COMMIT    ?= $(shell git rev-parse --short=8 HEAD 2>/dev/null || echo unknown)
DIST      ?= dist
TAGS      ?=
OUT       ?= test/out
VENV      ?= .venv
TOOLS     ?= .tools
PACKER_VERSION := 1.9.5
PACKER_SHA256 := 6f8272658a6d606583c2b3deaad272233db6e84a6ee651bf17a0d46d8cea4a9c

# Build tools for Linux x86_64, each checked against its SHA-256. The Rust version is in rust-toolchain.toml.
ZIG_VERSION := 0.17.1
ZIG_SHA256 := 3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a
ZIGBUILD_VERSION := 0.25.1
ZIGBUILD_SHA256 := 20a4b392889ff06823585df5df214db0ba10d083763efe2aa52f097f3fbb6715
DENY_VERSION := 0.22.3
DENY_SHA256 := f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c

PY        := $(VENV)/bin/python
PACKER    := $(TOOLS)/packer
ZIG       := $(abspath $(TOOLS))/zig-$(ZIG_VERSION)/zig
ZIGBUILD  := $(abspath $(TOOLS))/cargo-zigbuild-$(ZIGBUILD_VERSION)/cargo-zigbuild
DENY      := $(abspath $(TOOLS))/cargo-deny-$(DENY_VERSION)/cargo-deny

.PHONY: help
help: ## Show this help
	@grep -hE '^[a-zA-Z0-9_.-]+:.*?## ' $(MAKEFILE_LIST) | sort | awk 'BEGIN{FS=":.*?## "}{printf "  \033[36m%-22s\033[0m %s\n", $$1, $$2}'

##@ Build

.PHONY: build
build: build-server build-client ## Build server + client for this machine into dist/

# File names on the release page (install.sh and install.ps1 know them) and the Rust target of each
CLIENTS := \
	linux-amd64=x86_64-unknown-linux-musl linux-arm64=aarch64-unknown-linux-musl linux-arm=armv7-unknown-linux-musleabihf \
	macOS-amd64=x86_64-apple-darwin macOS-arm64=aarch64-apple-darwin \
	windows-amd64.exe=x86_64-pc-windows-gnullvm windows-386.exe=i686-pc-windows-gnullvm windows-arm64.exe=aarch64-pc-windows-gnullvm
CLIENT_TARGETS := $(foreach c,$(CLIENTS),$(lastword $(subst =, ,$(c))))
SERVER_TARGET := x86_64-unknown-linux-musl
INVENTORY := lanista-server/ansible/range-management/dynamic-inventory
CARGO_OUT := $(or $(CARGO_TARGET_DIR),target)
CARGO_REGISTRY := $(or $(CARGO_HOME),$(HOME)/.cargo)/registry/src

# TAGS=embedwebui puts the web UI into the server
FEATURES = $(subst embedwebui,embed-webui,$(TAGS))

RELEASE_ENV = LANISTA_VERSION="$(VERSION)" LANISTA_COMMIT="$(COMMIT)"
# zig has the C libraries of every platform, so one Linux machine builds everything and needs no other compiler.
# SDKROOT: see scripts/macos-stubs/README. Without MACOSX_DEPLOYMENT_TARGET the programs need macOS 15.
# The remapping keeps the builder's home directory out of the programs.
ZIG_CARGO = PATH="$(dir $(ZIGBUILD)):$$PATH" CARGO_ZIGBUILD_ZIG_PATH="$(ZIG)" SDKROOT="$(CURDIR)/scripts/macos-stubs" MACOSX_DEPLOYMENT_TARGET=11.0 $(RELEASE_ENV) \
	RUSTFLAGS="--remap-path-prefix=$(CARGO_REGISTRY)=/cargo --remap-path-prefix=$(CURDIR)=/lanista" \
	cargo zigbuild --release --locked

.PHONY: rust-targets
rust-targets: $(ZIG) $(ZIGBUILD)
	@rustup -q target add $(CLIENT_TARGETS)

.PHONY: build-inventory
build-inventory: rust-targets ## Build the dynamic-inventory program (embedded into the server)
	$(ZIG_CARGO) -p lanista-inventory --target $(SERVER_TARGET)
	@# only when it changed: a new file time makes cargo build the server again
	@new=$(CARGO_OUT)/$(SERVER_TARGET)/release/dynamic-inventory; cmp -s $$new $(INVENTORY) || cp $$new $(INVENTORY)

# The server contains it, so nothing of the server compiles without it. For checks and tests any version will do
$(INVENTORY):
	$(MAKE) build-inventory

# The collections and roles of requirements.yml, which the server contains too
ADDONS := lanista-server/ansible/addons/requirements.yml
$(ADDONS): lanista-server/ansible/requirements.yml scripts/addons.py | $(VENV)/.ok
	$(PY) scripts/addons.py build

.PHONY: addons
addons: $(ADDONS) ## Get the Ansible collections and roles that the server contains

.PHONY: check-addons
check-addons: $(VENV)/.ok ## Network: are there newer versions of the Ansible collections and roles?
	$(PY) scripts/addons.py check

.PHONY: check-vulnerabilities
check-vulnerabilities: ## Network: do the Rust and web UI libraries that we use have known vulnerabilities?
	python3 scripts/check-vulnerabilities.py

.PHONY: build-server
build-server: build-inventory $(ADDONS) ## Build lanista-server (Linux x86_64, static)
	@mkdir -p $(DIST)
	$(ZIG_CARGO) -p lanista-server --target $(SERVER_TARGET) --features "$(FEATURES)"
	cp $(CARGO_OUT)/$(SERVER_TARGET)/release/lanista-server $(DIST)/lanista-server

.PHONY: build-client
ifeq ($(shell uname -sm),Linux x86_64)
build-client: rust-targets ## Build the lanista client for this machine
	@mkdir -p $(DIST)
	$(ZIG_CARGO) -p lanista-client --target $(SERVER_TARGET)
	cp --remove-destination $(CARGO_OUT)/$(SERVER_TARGET)/release/lanista $(DIST)/lanista
else # other machines use their own compiler and linker
build-client:
	@mkdir -p $(DIST)
	$(RELEASE_ENV) cargo build --release --locked -p lanista-client
	cp --remove-destination $(CARGO_OUT)/release/lanista $(DIST)/lanista
endif

.PHONY: build-client-all
build-client-all: rust-targets ## Cross-compile the client for every release platform
	@mkdir -p $(DIST)
	$(ZIG_CARGO) -p lanista-client $(addprefix --target ,$(CLIENT_TARGETS))
	@set -e; for c in $(CLIENTS); do name=$${c%=*}; ext=""; [[ $$name == *.exe ]] && ext=.exe; \
	  cp $(CARGO_OUT)/$${c#*=}/release/lanista$$ext $(DIST)/lanista-client_$$name; echo "  $(DIST)/lanista-client_$$name"; \
	done

# Node 22 or newer builds and tests the web UI; with an older one, or none, it runs in a container.
NODE := $(shell node -e 'process.exit(process.versions.node.split(".")[0] >= 22 ? 0 : 1)' 2>/dev/null || \
	echo docker run --rm -v "$(CURDIR)/webui":/w -w /w -u $$(id -u):$$(id -g) -e HOME=/tmp node:26-slim)

.PHONY: webui
webui: ## Build the web UI (webui/) into lanista-api/webUI; embed it with TAGS=embedwebui
	cd webui && $(NODE) sh -c "npm ci --no-audit --no-fund && npm run build"
	rm -rf lanista-api/webUI && cp -r webui/dist lanista-api/webUI

.PHONY: release
release: build-server build-client-all ## Build all release assets + checksums file into dist/
	cd $(DIST) && rm -f lanista_*_checksums.txt && sha256sum lanista-server lanista-client_* > lanista_$(VERSION)_checksums.txt
	@echo "Release assets in $(DIST)/ (version $(VERSION))"

.PHONY: notices
notices: $(ZIG) ## Write crates/*/THIRD_PARTY_NOTICES.md: the licenses of the libraries in each program
	python3 scripts/rust-notices.py $(dir $(ZIG))

.PHONY: clean
clean: ## Remove build and test outputs
	rm -rf $(DIST) $(OUT) lanista-server/ansible/range-management/dynamic-inventory lanista-server/ansible/addons webui/dist lanista-api/webUI

##@ Tooling

.PHONY: tools
tools: $(VENV)/.ok $(PACKER) $(DENY) ## Install local test tooling (.venv, packer, cargo-deny)

$(VENV)/.ok: test/tools/requirements.txt
	python3 -m venv $(VENV)
	$(VENV)/bin/pip install -q --upgrade pip
	$(VENV)/bin/pip install -q -r test/tools/requirements.txt
	touch $@

$(PACKER):
	@mkdir -p $(TOOLS)
	curl -fsSL -o $(TOOLS)/packer.zip https://releases.hashicorp.com/packer/$(PACKER_VERSION)/packer_$(PACKER_VERSION)_linux_amd64.zip
	echo "$(PACKER_SHA256)  $(TOOLS)/packer.zip" | sha256sum -c --quiet -
	cd $(TOOLS) && python3 -c "import zipfile; zipfile.ZipFile('packer.zip').extract('packer')" && chmod +x packer && rm packer.zip

# $(call fetch,url,sha256): unpack an archive with one top directory into the directory of the target
define fetch
	@mkdir -p $(@D)
	curl -fsSL --retry 3 -o $(@D)/archive $(1)
	echo "$(2)  $(@D)/archive" | sha256sum -c --quiet -
	tar -xf $(@D)/archive -C $(@D) --strip-components=1 && touch $@
endef

$(ZIG):
	$(call fetch,https://ziglang.org/download/$(ZIG_VERSION)/zig-x86_64-linux-$(ZIG_VERSION).tar.xz,$(ZIG_SHA256))

$(ZIGBUILD):
	$(call fetch,https://github.com/rust-cross/cargo-zigbuild/releases/download/v$(ZIGBUILD_VERSION)/cargo-zigbuild-x86_64-unknown-linux-musl.tar.xz,$(ZIGBUILD_SHA256))

$(DENY):
	$(call fetch,https://github.com/EmbarkStudios/cargo-deny/releases/download/$(DENY_VERSION)/cargo-deny-$(DENY_VERSION)-x86_64-unknown-linux-musl.tar.gz,$(DENY_SHA256))

##@ Tests (fast: run on every commit)

.PHONY: lint
lint: lint-rust lint-licenses lint-shell lint-yaml lint-schema lint-templates lint-packer lint-no-paywall lint-names lint-docs ## L0: all static checks

.PHONY: templates
templates: ## Regenerate the Windows templates from templates/_generator
	python3 templates/_generator/generate.py

.PHONY: lint-templates
lint-templates: ## L0: generated templates must match their generator
	python3 templates/_generator/generate.py --check

.PHONY: lint-no-paywall
lint-no-paywall: ## L0: no license/entitlement checks may come back (PLAN.md Phase 2)
	@if git grep -n -E 'HasEntitlement|lanista_entitlements|ENTERPRISE_PLUGIN|PRO_ROLES|keygen-sh|license\.lanista\.cloud' -- ':!*.md' ':!docs' ':!Makefile'; then \
		echo "paywall/license code found (see above)"; exit 1; else echo "ok   no paywall checks"; fi

.PHONY: lint-rust
lint-rust: $(ADDONS) | $(INVENTORY) ## L0: cargo fmt + clippy, warnings are errors
	cargo fmt --all --check
	cargo clippy --workspace --all-targets --locked -- -D warnings
	cargo clippy -p lanista-e2e --all-targets --features e2e --locked -- -D warnings

.PHONY: lint-licenses
lint-licenses: $(DENY) ## L0: every Rust library has a license that fits AGPL-3.0 and comes from crates.io (deny.toml)
	$(DENY) --locked check licenses bans sources

ANSIBLE_OWN := lanista-server/ansible/range-management/tasks/lanista lanista-server/ansible/range-management/tasks/bootstrap \
	'lanista-server/ansible/range-management/tasks/router/*wireguard*' 'lanista-server/ansible/range-management/tasks/router/lanista*' source

.PHONY: lint-shell
lint-shell: $(VENV)/.ok ## L0: shellcheck on our shell scripts
	@# `cmd | grep -q` fails at random under pipefail: grep stops reading on a match and cmd dies of SIGPIPE
	@if git grep -nE '\| *grep -[A-Za-z]*q' -- $(ANSIBLE_OWN); then echo "use: grep PATTERN >/dev/null"; exit 1; fi
	$(VENV)/bin/shellcheck -S warning install.sh lanista-server/ansible/install-addons.sh scripts/one-test.sh test/install/*.sh test/lab/*.sh

.PHONY: lint-yaml
lint-yaml: $(VENV)/.ok $(ADDONS) ## L0: yamllint + ansible syntax checks on Lanista-owned YAML
	$(VENV)/bin/yamllint -c test/tools/yamllint.yml $$(ls -d test/fixtures test/ansible source test/tools/source_syntax.yml test/tools/bootstrap_syntax.yml .github lanista-server/ansible/range-management/tasks/lanista lanista-server/ansible/range-management/tasks/bootstrap 2>/dev/null)
	$(PY) test/tools/ansible_syntax.py

.PHONY: lint-schema
lint-schema: $(VENV)/.ok ## L0: validate every fixture range config against the JSON schema
	cmp lanista-server/ansible/user-files/range-config.jsonschema docs/static/schemas/range-config.json
	$(PY) test/tools/validate_range_configs.py

.PHONY: lint-packer
lint-packer: $(VENV)/.ok $(PACKER) ## L0: packer fmt/validate + render Autounattend templates for every template
	PACKER=$(PACKER) $(PY) test/tools/packer_check.py lanista-server/packer

.PHONY: check-downloads
check-downloads: $(VENV)/.ok $(PACKER) ## Network: evaluate data sources and check every template download URL still works
	LANISTA_NETWORK_CHECKS=1 PACKER=$(PACKER) $(PY) test/tools/packer_check.py lanista-server/packer

.PHONY: test-unit
test-unit: $(ADDONS) | $(INVENTORY) ## L1: Rust unit tests, also of the helpers of the lab tests
	cargo test --workspace --locked

.PHONY: test-webui
test-webui: ## L1: web UI unit tests (vitest) + TypeScript typecheck
	cd webui && $(NODE) sh -c "npm ci --no-audit --no-fund && npm test && npm run typecheck"

.PHONY: lint-names
lint-names: ## L0: the old project name is only used where it has to be
	scripts/check-names.sh

.PHONY: test-install-script
test-install-script: build-client ## L1: run install.sh against a fake local release server
	bash test/install/test_install_script.sh

.PHONY: test-docs
test-docs: build-client ## L1: every lanista command in the docs must exist in the client
	python3 scripts/check-doc-commands.py dist/lanista
	@sum() { find docs -name '*.md' | sort | xargs cat | sha256sum; }; before=$$(sum); \
		python3 scripts/gen-cli-docs.py dist/lanista && python3 scripts/docs.py nav && \
		{ [ "$$before" = "$$(sum)" ] || { echo 'The CLI reference was out of date. It is right now: commit it'; exit 1; }; }

# $(call rust_text,CONSTANT): its value in the code that installs Headscale; rustfmt may put it on the next line
rust_text = $(shell tr '\n' ' ' <crates/lanista-api/src/headscale.rs | sed -nE 's/.*const $(1): *&str *= *"([^"]*)".*/\1/p')
HEADSCALE_VERSION := $(call rust_text,HEADSCALE_VERSION)
HEADSCALE := $(CURDIR)/.tools/headscale-$(HEADSCALE_VERSION)
$(HEADSCALE):
	@mkdir -p .tools
	curl -fsSL -o $@.tmp https://github.com/juanfont/headscale/releases/download/v$(HEADSCALE_VERSION)/headscale_$(HEADSCALE_VERSION)_linux_amd64
	echo "$(call rust_text,HEADSCALE_SHA256)  $@.tmp" | sha256sum -c -
	chmod +x $@.tmp && mv $@.tmp $@

.PHONY: test-tailnet
test-tailnet: $(HEADSCALE) ## L1: tailnets against a real Headscale server
	LANISTA_HEADSCALE_BIN=$(HEADSCALE) cargo test --locked -p lanista-api with_real_headscale -- --nocapture 2>&1 | scripts/one-test.sh

.PHONY: test-git
test-git: ## L2: test accounts and sign-in with a real GitLab (needs docker and 5 GB of memory)
	test/git/run.sh

.PHONY: test-guacamole
test-guacamole: ## L2: test the Guacamole sync with a real Guacamole (needs docker)
	test/guacamole/run.sh

.PHONY: test-ansible
test-ansible: ## L2: run Lanista Ansible task tests in Debian containers (needs docker; ANSIBLE=2.18 for the older version)
	ANSIBLE=$(ANSIBLE) bash test/ansible/run.sh $(ROLE)

.PHONY: test
test: lint test-unit test-install-script test-docs test-ansible test-git test-guacamole ## L0-L2: everything that needs no lab

##@ Tests (lab: need a Lanista test server, see test/README.md)

# $(call lab,NAMES,TIME LIMIT,HOW MANY AT ONCE): runs the suites of test/e2e whose names start with NAMES
lab = @mkdir -p $(OUT); set -o pipefail; LANISTA_FEATURE="$(or $(FEATURE),$(LANISTA_FEATURE))" cargo test --locked -p lanista-e2e --features e2e --test lab -- \
	$(1) --timeout $(2) --parallel $(3) 2>&1 | tee $(OUT)/$@.log

.PHONY: test-api
test-api: build-client ## L3: access, quotas, exercises and blueprints through the CLI; no VMs, a few minutes
	$(call lab,TestAPI,60m,4)

# How many suites run at once. Each has its own user and range; 3 fit in about 16 GB of RAM.
PARALLEL ?= 3

.PHONY: test-e2e
test-e2e: build-client ## L4: features, tested from inside the VMs (FEATURE=vms,links,.. PARALLEL=3, see test/README.md)
	$(call lab,TestE2E,8h,$(PARALLEL))

.PHONY: test-blueprints
test-blueprints: build-client ## L4: the large labs, one at a time (FEATURE=telemetry,goad; GOAD needs 50 GB of RAM)
	$(call lab,TestBlueprint,12h,1)

.PHONY: test-browser
test-browser: $(VENV)/.browser build-client ## L4: the web UI in a real browser (DEPLOY=1 also deploys and uses the VMs, DEPLOY=windows also a Windows VM)
	DEPLOY=$(DEPLOY) $(PY) test/browser/test_webui.py $(TEST)

.PHONY: test-browser-local
test-browser-local: $(VENV)/.browser build-client build-server ## L2: the web UI in a real browser, with a pretend Proxmox in a container (TEST=test_builder)
	PYTHON=$(PY) test/browser/local.sh $(DIST)/lanista-server $(TEST)

$(VENV)/.browser: $(VENV)/.ok test/browser/requirements.txt
	$(VENV)/bin/pip install -q -r test/browser/requirements.txt
	$(VENV)/bin/playwright install chromium
	touch $@

.PHONY: test-install
test-install: release ## L5: install on a clean Debian VM (LANISTA_INSTALL_HOST=root@ip)
	bash test/lab/test_install.sh $(DIST)/lanista-server

.PHONY: test-templates
test-templates: export LANISTA_TEMPLATE = $(TEMPLATE)
test-templates: export LANISTA_TEMPLATE_VARS = $(TEMPLATE_VARS)
test-templates: FEATURE = templates,templates-ad
test-templates: build-client ## L6: build (TEMPLATE=name,..|all, TEMPLATE_VARS=k=v,..) + verify non-eval templates
	$(call lab,TestTemplates,12h,2)

.PHONY: test-all
test-all: test test-install test-api test-templates test-e2e test-browser test-blueprints ## Everything, in order

.PHONY: cli-docs
cli-docs: build-client ## Regenerate the CLI reference in docs/
	python3 scripts/gen-cli-docs.py dist/lanista
	python3 scripts/docs.py nav

.PHONY: docs
docs: ## Write the menus and links of docs/ after you added, moved or renamed a page (docs/menu.json)
	python3 scripts/docs.py nav

.PHONY: lint-docs
lint-docs: ## L0: every link in the docs works, and GitHub can show every page
	python3 scripts/docs.py check
