Describe 'Formatter'
  Data <<'EOF'
    suite data
EOF

  Context 'headings'
    Parameters
      1 "#"
      2 "##"
    End

    It 'renders heading level'
      Data <<< "input"
      When call render_heading "$1" "Title"
      The output should eq "$2 Title"
    End

    It 'reads stdin'
      Data
        #|line one
        #|End
      End
      When call count_lines
      The output should eq 1
    End
  End

  Context
    BeforeEach 'setup_alt'
    It 'handles anonymous context'
      When call true
      The status should be success
    End
  End
End
