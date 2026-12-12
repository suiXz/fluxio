.PHONY: check coverage linux demo perf graph install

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

APP := $(HOME)/Applications/Fluxio.app
ICONSET := target/fluxio.iconset

# The binary is compressed by the file system (macOS unpacks it on the fly): grammars shrink a lot.
# `install` and `mv` replace each file (new inode): overwriting a running binary in place gets it killed at its next launch.
install:
	cargo build --release -p fluxio-app
	mkdir -p "$(APP)/Contents/MacOS" "$(APP)/Contents/Resources" $(ICONSET)
	ditto --noclone --hfsCompression target/release/fluxio "$(APP)/Contents/MacOS/fluxio.new"
	mv -f "$(APP)/Contents/MacOS/fluxio.new" "$(APP)/Contents/MacOS/fluxio"
	install -m 644 packaging/Info.plist "$(APP)/Contents/Info.plist"
	python3 -I scripts/make-icon.py target/fluxio-icon.png
	for s in 16 32 128 256 512; do \
		sips -z $$s $$s target/fluxio-icon.png --out $(ICONSET)/icon_$${s}x$${s}.png >/dev/null; \
		sips -z $$((s * 2)) $$((s * 2)) target/fluxio-icon.png --out $(ICONSET)/icon_$${s}x$${s}@2x.png >/dev/null; \
	done
	iconutil -c icns $(ICONSET) -o target/fluxio.icns
	install -m 644 target/fluxio.icns "$(APP)/Contents/Resources/fluxio.icns"
	mkdir -p $(HOME)/.local/bin
	install -m 755 scripts/fluxio $(HOME)/.local/bin/fluxio
	@case ":$$PATH:" in *":$(HOME)/.local/bin:"*) ;; *) echo "~/.local/bin n'est pas dans le PATH : ajoute-le dans ~/.zshrc pour utiliser la commande fluxio." ;; esac
