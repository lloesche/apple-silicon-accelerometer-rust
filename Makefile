# The sensor daemon and its dashboard, from this folder:
#
#   make                          both
#   make spud                     the daemon, target/release/spud
#   make spud-top                 the dashboard, target/release/spud-top
#   make install                  installs the daemon as a service of yours,
#                                 started now and at every login; again, to
#                                 update it. No sudo (spud/macos/service.sh)
#   make uninstall                stops the service and removes it
#   make pkg                      an installer, for other Macs too:
#                                 target/release/spud-VERSION.pkg, signed if
#                                 told how (spud/macos/pkg/build.sh)
#   make test                     every test. They need python3, and macimu
#                                 next to this folder (see README.md): the
#                                 memory is checked with its Python code
#   make test-swift               the tests of the Swift library. They need
#                                 Xcode
#   make test-sensors             reads the real sensors with spud and with
#                                 macimu's Python code at the same time,
#                                 and compares them (SUDO=sudo where macOS
#                                 refuses them)
#   make test-pkg                 what the installer's scripts do, in a
#                                 temporary folder, without root
#   make lint                     the formatting and clippy, warnings refused
#   make clean                    removes the build output
#
# Everything lands in target/release (or $CARGO_TARGET_DIR/release).
# rust-toolchain.toml picks Rust; CARGO picks another cargo, e.g.
# make CARGO="cargo +1.100.0".

CARGO ?= cargo
TARGET_DIR := $(or $(CARGO_TARGET_DIR),target)
RELEASE := $(TARGET_DIR)/release

PYTHON ?= python3

# The programs name the source files they are from. This leaves out the folders
# those are in on this Mac, which name the user.
export RUSTFLAGS += --remap-path-prefix=$(or $(CARGO_HOME),$(HOME)/.cargo)=cargo --remap-path-prefix=$(CURDIR)=.

.PHONY: all spud spud-top install uninstall pkg test test-swift test-sensors test-pkg lint clean

all: spud spud-top

spud:
	$(CARGO) build --release --locked -p spud
	@echo "Built $(RELEASE)/spud"

spud-top:
	$(CARGO) build --release --locked -p spud-top
	@echo "Built $(RELEASE)/spud-top"

install: spud
	bash spud/macos/service.sh install "$(RELEASE)/spud"

uninstall:
	bash spud/macos/service.sh uninstall

pkg: spud spud-top
	bash spud/macos/pkg/build.sh "$(RELEASE)" \
		"$$($(CARGO) pkgid -p spud | sed 's/.*[#@]//')"

test:
	$(CARGO) test --release --locked --workspace --no-fail-fast

test-swift:
	swift test

# Python by its path: sudo may find another one by the name.
test-sensors: spud
	$(SUDO) "$$($(PYTHON) -c 'import sys; print(sys.executable)')" \
		spud/tests/python/live.py "$(RELEASE)/spud"

test-pkg: spud
	bash spud/tests/pkg.sh "$(RELEASE)/spud"

lint:
	$(CARGO) fmt --all --check
	$(CARGO) clippy --workspace --all-targets --locked -- -D warnings

clean:
	$(CARGO) clean
