Describe 'Formatter'
  Context 'headings'
    It 'renders level one heading'
      When call render_heading 1 "Title"
      The output should eq "# Title"
    End

    It 'strips trailing hashes'
      When call strip_hashes "Title ###"
      The output should eq "Title"
    End

    It 'normalizes whitespace in title'
      When call normalize_title "a   b"
      The output should eq "a b"
    End

    It 'escapes angle brackets'
      When call escape_html "<a>"
      The output should eq "&lt;a&gt;"
    End
  End

  Context 'inline'
    It 'wraps bold text'
      When call render_bold "hi"
      The output should eq "**hi**"
    End
  End
End
