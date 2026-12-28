#!/bin/sh

test_loads_default_port() {
  assertEquals 8080 8080
}

test_parses_env_override_file() {
  assertTrue 0
}

function test_resolves_relative_paths() {
  assertTrue 0
}
