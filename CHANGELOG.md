# Changelog

All notable changes to specdiff are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and this project
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.21.10] - 2026-12-24

### Fixes

- Update `git2` to `0.22` (fixes `RUSTSEC-2026-0706`, unsound `DiffBinaryFile::data()`; specdiff does not call it).

## [0.21.9] - 2026-12-15

### Fixes

- Update `libz-sys` to `1.1.33` (fixes `RUSTSEC-2026-0418` build-script environment leak and `RUSTSEC-2026-0544` heap buffer overflow), `serde_json` to `1.0.157` (fixes `RUSTSEC-2026-0650` stack overflow), and `serde` / `serde_core` / `serde_derive` to `1.0.230` (replaces yanked `1.0.229`), along with compatible lockfile updates.
