SHELL := /bin/bash
.SHELLFLAGS := -eu -o pipefail -c

PORT ?= 8000
SMOKE_PORT ?= 18000
RECENT_STORIES := https://hn.algolia.com/api/v1/search_by_date?tags=story&numericFilters=points%3E20&hitsPerPage=100

.PHONY: help build web test lint format check audit ci demo smoke run dev-api dev-web docker-build docker-check docker-run hooks clean
.DELETE_ON_ERROR:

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

audit: ## Check dependencies for known vulnerabilities (needs cargo-audit)
	cargo audit

ci: check web audit docker-check ## Run everything CI does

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
	kill -0 $$server || { cat target/smoke/log; exit 1; }

run: web ## Serve the API and web demo at http://localhost:8000
	PORT=$(PORT) cargo run --release -p community-pulse-server

dev-api: ## Run the API for use with dev-web
	cargo run -p community-pulse-server

dev-web: ## Serve the web demo with live reload at http://localhost:8080
	cd crates/web && trunk serve

docker-build: ## Build the production image
	docker build -t community-pulse .

docker-check: docker-build ## Check that the production image starts and serves the demo
	@id=$$(docker run --rm -d -p 127.0.0.1:$(SMOKE_PORT):8000 community-pulse); \
	trap 'docker stop $$id > /dev/null' EXIT; \
	for path in /health /; do \
		curl -fsS --retry 5 --retry-all-errors -o /dev/null -w "%{http_code} $$path\n" \
			"http://127.0.0.1:$(SMOKE_PORT)$$path" || { docker logs $$id; exit 1; }; \
	done

docker-run: docker-build ## Run the production image
	docker run --rm -p $(PORT):8000 community-pulse

hooks: ## Install the pre-commit and pre-push hooks
	pre-commit install --hook-type pre-commit --hook-type pre-push

clean: ## Remove build output
	cargo clean
	rm -rf crates/web/dist
