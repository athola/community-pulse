# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0] - 2026-12-30

The project is now a Rust library with a Rust server and a Leptos demo.

### Added
- `community-pulse` library crate. Its graph measures match the Python version.
  Scores differ through the changes to the mention ratio, topic matching, text
  length and centrality below.
- The graph on phones can be used by touch or keyboard. Each topic has a target of
  at least 44 pixels, and names the topics it shares posts with.
- The demo explains what went wrong, offers to try again or to reload an outdated
  page, and says so if it cannot start.
- Topics include `pulse_rank` and `mention_rank`.
- `/pulse/compare` includes `captured_at` and `warning`.
- `Topics` lets library users add topics or replace the built-in ones. `Sense`
  describes words that have other meanings. `Pulse::baseline` holds the counts to
  pass to a later call.
- `TOPICS_PATH` names a file with more topics for the server.
- `trend_since` in `/pulse/current` and `/pulse/graph` tells which time trends
  are measured from.

### Changed
- The server computes one result every two minutes in the background and shares
  it. Each request used to fetch 100 stories again and wait for them. It pauses
  after 10 minutes without visitors.
- A refresh takes 2 requests, not 101: stories come from the Hacker News search
  API in one batch.
- `velocity` is now `mention_ratio`, and `temporal_velocity` is `trend`.
- `clusters` in `/pulse/graph` are connected groups of at least three topics, and
  have only `topics`, a list of slugs. They were the top three topics, with `id`,
  `topic_ids`, `collective_velocity` and `size`.
- In `/pulse/compare`, `hypothesis_supported` is now `rankings_differ`. `reasons`
  holds fixed values such as `high_centrality` in place of English text.
- `mention_ratio` compares a topic with the average topic. It was divided by posts
  per topic, so posts about no known topic lowered it.
- `trend` is 2 for a topic that had no mentions earlier. It was empty before.
  `earlier_mentions` tells it from a topic that doubled.
- Trends compare with counts that are about a day old, and are empty until there
  is an hour of history. They compared with the newest of 24 hourly snapshots.
- Render runs one Docker service in place of two, and deploys only after CI has
  passed. Its settings are `PORT`, `WEB_DIR` and `BASELINE_PATH`.
- Topics are identified by `slug`. `id` is gone, and edges refer to slugs.
- Edges have `shared_posts` only; `weight` was the same number.
- All edges above `min_edge_weight` are returned, strongest first. Only the first
  15 were returned before.
- `/pulse/live/compare` is now `/pulse/compare`.
- When Hacker News is down, the API serves its last result with a warning, or
  `503`. It used to return invented topics.
- Post text is read up to 100,000 characters. A swapped argument had limited it
  to 1,000.
- Topic keywords match whole words, anywhere in a post. "trust" no longer counts
  as Rust, or "lawsuit" as AWS.
- The words beside "Go", "Rust", "Cargo", "React" and "Angular" decide whether
  they mean the technology, so "Pokémon Go" and "cargo ship" are ignored. The
  same goes for "security", "founder" and "funding".
- Invalid parameters give `400` with `{"detail": "..."}`. They gave `422`. A `limit`
  above 100 is lowered to 100. It was refused.
- The body of a `429` is `{"detail": "..."}`. It had `error`, `message` and
  `retry_after`, which is now a header.
- `/health` gives `503` if the data is no longer renewed.
- The rate limit is 120 requests per client in any minute on `/pulse` endpoints,
  set with `RATE_LIMIT`. Behind a proxy, set `CLIENT_IP_HEADER`.

### Fixed
- Centrality was 0 for every topic when the graph had several groups of similar
  strength.
- Topics with equal counts no longer differ between the rankings in
  `/pulse/compare`.
- `/pulse/compare` no longer gives strong signals as the reason a topic lost
  places.
- New versions are released. The workflow that created the tag could not start
  the release workflow. A release that failed is tried again on the next push.

### Removed
- `/pulse/live`, which duplicated `/pulse/current`, and `num_stories`.
- `snapshot_id` and `data_source` from responses, `clusters` from `/pulse/current`,
  and `explanation` and `direction` from the comparison.
- `/docs`, `/redoc` and `/openapi.json`.
- The Supabase deployment, with its workflows, migrations and secrets.
- Snapshots in `~/.community_pulse` are no longer read.
- PostgreSQL and its seed scripts. No API code used them.
- CORS settings. The server hosts the demo itself.
- `PULSE_*` threshold variables. They are constants in the library.

### Security
- Connections that send no request are closed after two minutes, and on Linux those
  that stop reading a reply after one. Replies from Hacker News are limited to
  16 MiB.

## [0.1.7] - 2025-12-24

### Fixed
- Deploy: Use REST API for uploads to control MIME types (Supabase Storage rejects charset suffix)
- Deploy: Align dry-run upload test with actual deploy method

## [0.1.6] - 2025-12-24

### Fixed
- Deploy: Use Storage REST API for bucket creation (SQL inserts don't register with Storage service)
- Deploy: Add proper bucket verification via REST API before uploads
- Deploy: Remove unreliable `supabase storage ls --experimental` checks
- Deploy: Add comprehensive dry-run validation

## [0.1.5] - 2025-12-23

### Changed
- Use true co-occurrence edges from shared posts in graph analysis

### Fixed
- CI: Use SQL for bucket creation and handle init messages
- CI: Handle errexit properly in storage bucket checks
- CI: Add --experimental flag to supabase storage ls commands
- CI: Apply same error handling fix to deploy-dry-run.yml

## [0.1.4] - 2025-12-22

### Fixed
- CI: Add error context for db migrations and storage bucket checks

## [0.1.3] - 2025-12-22

### Changed
- Replace hardcoded check names with regex pattern in CI

### Fixed
- CI: Improve error messages for version extraction and Supabase deployments
- CI: Create storage bucket before upload
- CI: Address PR review feedback

## [0.1.2] - 2025-12-22

### Changed
- Move pulse thresholds to Pydantic Settings config module

### Fixed
- CI: Add --experimental flag to supabase storage cp command
- Address PR review feedback for config validation

## [0.1.1] - 2025-12-20

### Added
- Release automation workflow
- Supabase local development support
- GitHub Actions CI/CD pipeline

### Fixed
- CI: Address PR review security and reliability issues

## [0.1.0] - 2025-12-16

### Added
- Initial POC implementation
- Velocity-based trend detection algorithm
- Co-occurrence graph analysis using rustworkx
- FastAPI backend with rate limiting
- React frontend with TailwindCSS
- Docker Compose development environment
- Comprehensive test suite with 95% coverage

### Fixed
- Replace global singleton with @cache decorator in snapshot_store
- Critical security and reliability issues from PR review

[Unreleased]: https://github.com/athola/community-pulse/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/athola/community-pulse/compare/v0.1.7...v0.2.0
[0.1.7]: https://github.com/athola/community-pulse/compare/ae69ac9...v0.1.7
[0.1.6]: https://github.com/athola/community-pulse/compare/v0.1.5...ae69ac9
[0.1.5]: https://github.com/athola/community-pulse/compare/v0.1.4...v0.1.5
[0.1.4]: https://github.com/athola/community-pulse/compare/v0.1.3...v0.1.4
[0.1.3]: https://github.com/athola/community-pulse/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/athola/community-pulse/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/athola/community-pulse/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/athola/community-pulse/releases/tag/v0.1.0
