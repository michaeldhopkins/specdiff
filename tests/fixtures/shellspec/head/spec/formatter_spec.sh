Describe 'Formatter'
  Context 'headings'
    It 'renders level one heading'
      When call render_heading 1 "Title"
      The output should eq "# Title"
    End

    It 'renders level two heading'
      When call render_heading 2 "Subtitle"
      The output should eq "## Subtitle"
    End

    It 'normalizes extra whitespace in title'
      When call normalize_title "a   b"
      The output should eq "a b"
    End
  End

  Context 'inline'
    It 'wraps bold text'
      When call render_bold "hi"
      The output should eq "**hi**"
    End

    It 'escapes angle brackets'
      When call escape_html "<a>"
      The output should eq "&lt;a&gt;"
    End
  End
End
