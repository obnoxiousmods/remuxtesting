.PHONY: check test matrix report

check:
	cargo fmt --all -- --check
	cargo clippy --all-targets --all-features -- -D warnings

test:
	cargo test --all-features

matrix:
	cargo run --release -- matrix --output results/raw/latest.json

report:
	cargo run --release -- report --input results/raw/latest.json --output reports/RESULTS.md
