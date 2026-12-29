# Changelog

All notable changes to specdiff are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and this project
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.23.1] - 2026-12-28

### Fixes

- Shell files with non-ASCII text could crash specdiff on Linux.

## [0.23.0] - 2026-12-28

### Features

- Read plain shell test scripts that name checks through custom pass/fail reporter functions (`echo`/`printf` with `ok`, `pass`, `fail`, or `not ok` and a positional argument, direct or via local variables, `shift`, and wrapper functions), keeping `test_*`, shUnit2, Bats, and ShellSpec outlines unchanged.

## [0.22.0] - 2026-12-28

### Features

- Add Swift support (XCTest `XCTestCase` subclasses, extensions, and inheritance; Swift Testing `@Suite` and `@Test`, display names, parameterized `arguments:`, and mixed files).
- Add shell support for Bats (`@test` and `bats_test_function`), ShellSpec (`Describe`/`Context`/`It`/`Example`/`Specify`/`End`), and shUnit2 or plain shell test scripts (`test_*` and `test[A-Z]*`, including extensionless shebang scripts under `test/` and `tests/`).

## [0.21.10] - 2026-12-24

### Fixes

- Update `git2` to `0.22` (fixes `RUSTSEC-2026-0706`, unsound `DiffBinaryFile::data()`; specdiff does not call it).

## [0.21.9] - 2026-12-15

### Fixes

- Update `libz-sys` to `1.1.33` (fixes `RUSTSEC-2026-0418` build-script environment leak and `RUSTSEC-2026-0544` heap buffer overflow), `serde_json` to `1.0.157` (fixes `RUSTSEC-2026-0650` stack overflow), and `serde` / `serde_core` / `serde_derive` to `1.0.230` (replaces yanked `1.0.229`), along with compatible lockfile updates.
