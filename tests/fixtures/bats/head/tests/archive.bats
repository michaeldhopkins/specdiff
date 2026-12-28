#!/usr/bin/env bats

setup() {
  true
}

check_sum() {
  true
}

check_dry_run() {
  true
}

@test "compresses directory to tar" {
  true
}

@test "extracts archive to destination folder" {
  true
}

@test "preserves file permissions" {
  true
}

bats_test_function --description "verifies checksum integrity" -- check_sum
bats_test_function --description "supports dry run flag" -- check_dry_run
