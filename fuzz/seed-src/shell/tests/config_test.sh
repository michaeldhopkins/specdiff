#!/usr/bin/env bash

cat <<'EOF' > /dev/null
test_fake_in_heredoc() {
  true
}
EOF

test_loads_default_port() {
  local n=$(( 1 << 3 ))
  case "$n" in
    (8) true ;;
    *) false ;;
  esac
}

testValidatesTimeout() {
  local s="line1
}
test_fake_in_string() { true; }
"
  [ -n "$s" ]
}

function test_resolves_paths {
  true
}

helper() {
  true
}
