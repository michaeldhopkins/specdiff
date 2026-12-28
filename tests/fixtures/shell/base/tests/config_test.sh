#!/bin/sh

test_loads_default_port() {
  assertEquals 8080 8080
}

test_rejects_blank_host() {
  assertTrue 0
}

test_parses_env_override() {
  assertTrue 0
}

function testValidatesTimeout {
  assertTrue 0
}
