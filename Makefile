.PHONY: check coverage linux demo perf graph app install update-key licenses dmg appimage setup

check:
	cargo fmt --all --check
	cargo clippy --workspace --all-targets -- -D warnings
	INSTA_UPDATE=no cargo test --workspace
	cargo deny check

# Fails when the tests run less than this share of the lines: raise it when coverage goes up.
COVERAGE_MIN := 94

coverage:
	INSTA_UPDATE=no cargo llvm-cov --workspace --summary-only --fail-under-lines $(COVERAGE_MIN)

linux:
	docker build -t fluxio-linux -f docker/Dockerfile .
	docker run --rm -v "$(CURDIR)":/src -v fluxio-cargo:/usr/local/cargo/registry \
		-v fluxio-target:/target fluxio-linux

demo:
	rm -rf .demo
	scripts/make-demo-repo.sh .demo

perf:
	cargo test --release -p fluxio-core --test perf -- --ignored

graph:
	cargo run --release -q -p fluxio-git --example graph -- $(REPO) $(ARGS)

APP := target/Fluxio.app
INSTALLED := $(HOME)/Applications/Fluxio.app
COMMAND := $(HOME)/.local/bin/fluxio

app:
	cargo build --release -p fluxio-app
	scripts/make-app.sh target/release/fluxio $(APP)

# The app is compressed by the file system (macOS unpacks it on the fly): grammars shrink a lot.
# The new app takes the place of the old one: a Fluxio that is open keeps its own files until it quits.
install: app
	mkdir -p "$(dir $(INSTALLED))" "$(dir $(COMMAND))"
	rm -rf "$(INSTALLED).new"
	ditto --noclone --hfsCompression $(APP) "$(INSTALLED).new"
	rm -rf "$(INSTALLED)"
	mv "$(INSTALLED).new" "$(INSTALLED)"
	ln -sf "$(INSTALLED)/Contents/Resources/fluxio" "$(COMMAND)"
	@case ":$$PATH:" in *":$(HOME)/.local/bin:"*) ;; *) echo "~/.local/bin n'est pas dans le PATH : ajoute-le dans ~/.zshrc pour utiliser la commande fluxio." ;; esac

# Once: the private key goes to this file, then to the secret UPDATE_KEY and to a safe place.
KEY := $(HOME)/fluxio-update-key

update-key:
	cargo run -q -p fluxio-update --example publish -- key "$(KEY)"

# Needs cargo-about, for the licenses of the packages the app is made with on this system.
TARGET := aarch64-apple-darwin

licenses:
	mkdir -p target
	cargo about generate --locked --fail -c packaging/about.toml -m crates/fluxio-app/Cargo.toml \
		--target $(TARGET) -o target/licenses.txt packaging/licenses.hbs

# FLUXIO_RELEASE: the app replaces itself when a new version is out.
dmg: licenses
	FLUXIO_RELEASE=1 cargo build --release -p fluxio-app
	cat packaging/git-license.txt >>target/licenses.txt
	scripts/get-git.sh macOS-$(shell uname -m) target/git
	scripts/make-app.sh target/release/fluxio $(APP) target/licenses.txt target/git
	scripts/make-dmg.sh $(APP) target/dist

# Made in a container, on an old Linux: the app runs there and on every newer one.
appimage: TARGET := x86_64-unknown-linux-gnu
appimage: licenses
	docker build --platform linux/amd64 -t fluxio-appimage packaging/linux
	docker run --rm --platform linux/amd64 -v "$(CURDIR)":/src -v fluxio-cargo:/cargo/registry \
		-v fluxio-appimage:/target fluxio-appimage

# In the shell of git, with the MSVC toolchain.
setup: TARGET := x86_64-pc-windows-msvc
setup: licenses
	FLUXIO_RELEASE=1 cargo build --release -p fluxio-app -p fluxio-command
	bash scripts/make-setup.sh target/release target/dist target/licenses.txt
