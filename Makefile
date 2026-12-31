SHELL := /bin/bash
.SHELLFLAGS := -eu -o pipefail -c

PORT ?= 8000
SMOKE_PORT ?= 18000
PLAYWRIGHT_VERSION := 1.66.1
RECENT_STORIES := https://hn.algolia.com/api/v1/search_by_date?tags=story&numericFilters=points%3E20&hitsPerPage=100

.PHONY: help build web test lint format check msrv browser-check audit ci demo smoke check-server run dev-api dev-web docker-build docker-check docker-run hooks clean

help: ## List targets
	@awk -F ':.*## ' '/^[a-z-]+:.*## / { printf "  %-14s %s\n", $$1, $$2 }' $(MAKEFILE_LIST)

build: web ## Build the web demo and the server for release
	cargo build --release --locked -p community-pulse-server

web: ## Build the web demo into crates/web/dist
	cd crates/web && trunk build --release --locked

test: ## Run all tests
	cargo test --locked --workspace

lint: ## Check formatting and run Clippy
	cargo fmt --all --check
	cargo clippy --locked --workspace --all-targets -- -D warnings

format: ## Format the code
	cargo fmt --all

check: lint test ## Run lint and tests

msrv: ## Check that the library builds with the oldest Rust version it supports
	@version=$$(sed -n 's/^rust-version = "\(.*\)"/\1/p' crates/core/Cargo.toml); \
	rustup run "$$version" cargo --version > /dev/null 2>&1 \
		|| rustup toolchain install "$$version" --profile minimal --no-self-update; \
	cargo "+$$version" check --locked -p community-pulse

browser-check: web ## Check the web demo in Chrome (CHROME=path if it is not found)
	@mkdir -p target/browser
	npm install --prefix target/browser --no-save --no-audit --no-fund --loglevel error \
		playwright-core@$(PLAYWRIGHT_VERSION)
	cargo build --locked -p community-pulse-server --example canned
	@target/debug/examples/canned $(SMOKE_PORT) crates/web/dist & server=$$!; \
	trap 'kill $$server 2>/dev/null || true' EXIT; \
	$(MAKE) --no-print-directory check-server URL=http://127.0.0.1:$(SMOKE_PORT); \
	NODE_PATH=target/browser/node_modules \
		node crates/web/tests/browser.cjs http://127.0.0.1:$(SMOKE_PORT)/

audit: ## Check dependencies for known vulnerabilities (needs cargo-audit)
	cargo audit

ci: check msrv browser-check audit docker-check ## Run everything CI does

demo: ## Rank the topics of recent Hacker News stories with the library
	curl -fsS --retry 5 --retry-all-errors '$(RECENT_STORIES)' \
		| cargo run --quiet --locked -p community-pulse --example rank

smoke: ## Check the server's API against the real Hacker News
	cargo build --locked -p community-pulse-server
	@mkdir -p target/smoke
	@PORT=$(SMOKE_PORT) BASELINE_PATH=target/smoke/baseline.json \
		target/debug/community-pulse-server > target/smoke/log 2>&1 & server=$$!; \
	trap 'kill $$server 2>/dev/null || true' EXIT; \
	for path in health pulse/current pulse/graph pulse/compare; do \
		curl -fsS -m 30 --retry 5 --retry-all-errors -o /dev/null \
			-w "%{http_code} /$$path (%{size_download} bytes)\n" \
			"http://127.0.0.1:$(SMOKE_PORT)/$$path" || { cat target/smoke/log; exit 1; }; \
	done; \
	curl -fsS "http://127.0.0.1:$(SMOKE_PORT)/pulse/current" \
		| jq -e '.topics | length > 0' > /dev/null || { echo "no topics found"; exit 1; }; \
	kill -0 $$server || { cat target/smoke/log; exit 1; }

check-server: # Check that the server at URL is healthy and has all files of the web demo
	@curl -fsS --connect-timeout 2 --retry 20 --retry-delay 1 --retry-all-errors \
		-o /dev/null $(URL)/health
	@files=$$(curl -fsS $(URL)/ | grep -oE '[a-z-]+-[0-9a-f]+(_bg)?\.(js|wasm|css)' | sort -u); \
	[[ $$files == *.wasm* && $$files == *.js* && $$files == *.css* ]]; \
	for file in $$files; do \
		curl -fsS -o /dev/null -w "%{http_code} $$file (%{size_download} bytes)\n" $(URL)/$$file; \
	done

run: web ## Serve the API and web demo at http://localhost:8000
	PORT=$(PORT) cargo run --release -p community-pulse-server

dev-api: ## Run the API for use with dev-web
	cargo run -p community-pulse-server

dev-web: ## Serve the web demo with live reload at http://localhost:8080
	cd crates/web && trunk serve

docker-build: ## Build the production image
	@mkdir -p target
	docker build -t community-pulse .

docker-check: docker-build ## Check that the production image starts and serves the demo
	@docker run --rm --name community-pulse-check -p 127.0.0.1:$(SMOKE_PORT):8000 \
		community-pulse > target/docker-check.log 2>&1 & \
	trap 'docker stop community-pulse-check > /dev/null 2>&1 || true' EXIT; \
	$(MAKE) --no-print-directory check-server URL=http://127.0.0.1:$(SMOKE_PORT) \
		|| { cat target/docker-check.log; exit 1; }; \
	docker cp community-pulse-check:/etc/ssl/certs/ca-certificates.crt - \
		| grep -ac 'BEGIN CERTIFICATE' > /dev/null \
		|| { echo "the image has no CA certificates, so it cannot reach Hacker News"; exit 1; }

docker-run: docker-build ## Run the production image
	docker run --rm -p $(PORT):8000 community-pulse

hooks: ## Install the pre-commit and pre-push hooks
	pre-commit install --hook-type pre-commit --hook-type pre-push

clean: ## Remove build output
	cargo clean
	rm -rf crates/web/dist
