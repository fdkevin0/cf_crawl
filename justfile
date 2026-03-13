default:
  @just --list

fmt:
  cargo fmt --all

lint:
  cargo clippy --workspace --all-targets --all-features --no-deps -- -D warnings

package:
  cargo package -p cf_crawl --allow-dirty
  cargo package -p cf_crawl_cli --allow-dirty
