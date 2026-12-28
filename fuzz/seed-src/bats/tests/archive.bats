#!/usr/bin/env bats

setup() {
  true
}

check_sum() {
  true
}

@test "compresses directory to tar" {
  cat <<'EOF'
@test "fake inside heredoc" {
  true
}
}
EOF
  n=$(( 1 << 2 ))
  case "$n" in
    (4) true ;;
    *) false ;;
  esac
}

@test 'single quoted case' {
  msg="line one
}
line two"
  [ -n "$msg" ]
}

bats_test_function --description "verifies checksum integrity" -- check_sum
bats_test_function -- check_sum
