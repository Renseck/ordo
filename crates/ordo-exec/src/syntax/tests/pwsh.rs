//! The lexer for PowerShell, case by case. The marks are those of [`marked`].

use ordo_model::Dialect;

use super::marked;

fn pwsh(text: &str) -> String {
    marked(Dialect::Pwsh, text)
}

#[test]
fn a_comment_begins_at_the_start_of_a_token_only() {
    assert_eq!(
        pwsh("Write-Output a#b c`#d # e\n$x = 1 <# f #> + 2 # g\n"),
        "Write-Output a#b c`#d «C:# e»\n«V:$x» = 1 «C:<# f #>» + 2 «C:# g»\n"
    );
    assert_eq!(
        pwsh("<# a\n ' \" #>\nexit 1 # b\r\n# c\r\n"),
        "«C:<# a»\n«C: ' \" #>»\n«K:exit» 1 «C:# b»\\r\n«C:# c»\\r\n"
    );
}

#[test]
fn a_string_ends_at_its_quote_and_a_doubled_quote_is_inside_it() {
    assert_eq!(
        pwsh("$a = 'it''s # no' # c\n$b = \"x `\" \"\" $y $($z.Count) # no\" # d\n"),
        "«V:$a» = «S:'it''s # no'» «C:# c»\n\
         «V:$b» = «S:\"x `\" \"\" »«V:$y»«S: »«V:$($z».Count«V:)»«S: # no\"» «C:# d»\n"
    );
    // In a single-quoted string nothing is a variable, and a backtick is a character.
    assert_eq!(pwsh("'$a `' # c\n"), "«S:'$a `'» «C:# c»\n");
    // PowerShell reads the curly quotes as quotes.
    assert_eq!(
        pwsh("$a = \u{2018}x # no\u{2019} # c\n$b = \u{201c}y # no\u{201d} # d\n"),
        "«V:$a» = «S:\u{2018}x # no\u{2019}» «C:# c»\n«V:$b» = «S:\u{201c}y # no\u{201d}» «C:# d»\n"
    );
}

#[test]
fn a_here_string_ends_at_a_line_that_begins_with_its_quote() {
    assert_eq!(
        pwsh("$a = @'\n$x # no\n '@\n\"@\n'@ # c\n"),
        "«V:$a» = «S:@'»\n«S:$x # no»\n«S: '@»\n«S:\"@»\n«S:'@» «C:# c»\n"
    );
    assert_eq!(
        pwsh("$a = @\"  \r\n$x '@ $(1 + 1)\r\n\"@ # c\r\n"),
        "«V:$a» = «S:@\"  \\r»\n«V:$x»«S: '@ »«V:$(»1 + 1«V:)»«S:\\r»\n«S:\"@» «C:# c»\\r\n"
    );
    // Without a line end behind its quote it is no here-string.
    assert_eq!(pwsh("$a = @'x' # c\n"), "«V:$a» = @«S:'x'» «C:# c»\n");
}

#[test]
fn a_keyword_is_one_at_the_start_of_a_statement_only() {
    assert_eq!(
        pwsh("if ($a) { return 1 } elseif ($b) { throw 'x' } else { exit 2 }\n"),
        "«K:if» («V:$a») { «K:return» 1 } «K:elseif» («V:$b») { «K:throw» «S:'x'» } «K:else» \
         { «K:exit» 2 }\n"
    );
    assert_eq!(
        pwsh("ForEach ($x in $y) { $x }; $y | foreach { $_ }\n$y |\n  foreach { $_ }\n"),
        "«K:ForEach» («V:$x» «K:in» «V:$y») { «V:$x» }«O:;» «V:$y» «O:|» foreach { «V:$_» }\n\
         «V:$y» «O:|»\n  foreach { «V:$_» }\n"
    );
    // As an argument, as the key of a hashtable and as part of a name it is a word.
    assert_eq!(
        pwsh("Write-Output if end; @{ end = 1; if = 2 }; exit.exe; $v = if ($a) { 1 }\n"),
        "Write-Output if end«O:;» @{ end = 1«O:;» if = 2 }«O:;» exit.exe«O:;» \
         «V:$v» = «K:if» («V:$a») { 1 }\n"
    );
    assert_eq!(
        pwsh("a `\n  if; cmd --% if \"x # no\n'y' # c\n"),
        "a `\n  if«O:;» cmd --% if \"x # no\n«S:'y'» «C:# c»\n"
    );
}

#[test]
fn where_the_lexer_cannot_know_everything_from_there_on_is_plain() {
    assert_eq!(
        pwsh("$a = 'b' # c\n$d = \"open\n# no\n'x'\n"),
        "«V:$a» = «S:'b'» «C:# c»\n«V:$d» = \"open\n# no\n'x'\n"
    );
    assert_eq!(
        pwsh("exit 1 # c\n<# open\n'x'\n"),
        "«K:exit» 1 «C:# c»\n<# open\n'x'\n"
    );
    assert_eq!(
        pwsh("'a' # c\n$b = @'\nopen\n '@\n"),
        "«S:'a'» «C:# c»\n«V:$b» = @'\nopen\n '@\n"
    );
    // A substitution without an end, with a whole string in it: from the substitution on.
    assert_eq!(
        pwsh("'a'; $b = $('c' # d\n"),
        "«S:'a'»«O:;» «V:$b» = $('c' # d\n"
    );
    let nested = |n: usize| format!("{}1{} # c\n", "$(".repeat(n), ")".repeat(n));
    let closed = format!("«V:{}» «C:# c»\n", ")".repeat(32));
    assert!(pwsh(&nested(32)).ends_with(&closed));
    let open = "$(".repeat(32);
    let rest = ")".repeat(33);
    assert_eq!(pwsh(&nested(33)), format!("«V:{open}»$(1{rest} # c\n"));
}
