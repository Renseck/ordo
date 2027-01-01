//! The lexer for `sh` and `bash`, case by case. The marks are those of [`marked`].

use ordo_model::Dialect;

use super::marked;

fn bash(text: &str) -> String {
    marked(Dialect::Bash, text)
}

#[test]
fn a_comment_begins_at_the_start_of_a_word_only() {
    assert_eq!(
        bash("echo hi # c\n# whole\necho a#b $# ${#x} ${x#y} \\# 'q # q' \"d # d\"\n"),
        "echo hi «C:# c»\n«C:# whole»\n\
         echo a#b «V:$#» «V:${#x}» «V:${x#y}» \\# «S:'q # q'» «S:\"d # d\"»\n"
    );
    // Inside backquotes it ends at the backquote that closes, as for the shell.
    assert_eq!(
        bash("echo `date # c` x # d\n"),
        "echo «V:`»date «C:# c»«V:`» x «C:# d»\n"
    );
    // Inside `$( )` it takes the rest of the line, and the `)` with it.
    assert_eq!(
        bash("echo $(date # c)\n) # d\n"),
        "echo «V:$(»date «C:# c)»\n«V:)» «C:# d»\n"
    );
}

#[test]
fn a_string_has_its_variables_and_the_code_of_its_substitutions() {
    assert_eq!(
        bash("echo \"a $(ls -l \"$d\") b\" $'a\\'b' $\"x\" ${a:-\"d e\"} \"${b:-'}'}\"\n"),
        "echo «S:\"a »«V:$(»ls -l «S:\"»«V:$d»«S:\"»«V:)»«S: b\"» «S:$'a\\'b'» $«S:\"x\"» \
         «V:${a:-»«S:\"d e\"»«V:}» «S:\"»«V:${b:-»«S:'}'»«V:}»«S:\"»\n"
    );
    // A string over lines is a string on each of them.
    assert_eq!(
        bash("echo \"a\n# b\nc\" # d\n"),
        "echo «S:\"a»\n«S:# b»\n«S:c\"» «C:# d»\n"
    );
}

#[test]
fn a_reserved_word_is_one_at_the_place_of_a_command_only() {
    assert_eq!(
        bash("if [ -f \"$f\" ]; then a; elif x; then y; else z; fi\n"),
        "«K:if» [ -f «S:\"»«V:$f»«S:\"» ]«O:;» «K:then» a«O:;» «K:elif» x«O:;» «K:then» y«O:;» \
         «K:else» z«O:;» «K:fi»\n"
    );
    assert_eq!(
        bash("for x in a b; do echo $x; done\nwhile read -r l; do :; done < f\n"),
        "«K:for» x «K:in» a b«O:;» «K:do» echo «V:$x»«O:;» «K:done»\n\
         «K:while» read -r l«O:;» «K:do» :«O:;» «K:done» «O:<» f\n"
    );
    assert_eq!(
        bash("case $x in\n  a|b) echo 1 ;;\n  *) echo 2 ;;\nesac\n"),
        "«K:case» «V:$x» «K:in»\n  a«O:|»b«O:)» echo 1 «O:;;»\n  *«O:)» echo 2 «O:;;»\n«K:esac»\n"
    );
    assert_eq!(
        bash("f() { local a=1; }\nfunction g { return 0; }\n{ a; } 2>&1 | tee f && b || c &\n"),
        "f«O:()» «K:{» local a=1«O:;» «K:}»\n«K:function» g «K:{» return 0«O:;» «K:}»\n\
         «K:{» a«O:;» «K:}» 2«O:>&»1 «O:|» tee f «O:&&» b «O:||» c «O:&»\n"
    );
    assert_eq!(
        bash("[[ $a == b && -n $c ]] && echo y\nif ! grep -q x f; then time ls; fi\n"),
        "«K:[[» «V:$a» == b «O:&&» -n «V:$c» «K:]]» «O:&&» echo y\n\
         «K:if» «K:!» grep -q x f«O:;» «K:then» «K:time» ls«O:;» «K:fi»\n"
    );
    // As an argument it is a word like any other.
    assert_eq!(
        bash("echo then fi; echo if\nselect x in a; do :; done\n"),
        "echo then fi«O:;» echo if\n«K:select» x «K:in» a«O:;» «K:do» :«O:;» «K:done»\n"
    );
}

#[test]
fn a_heredoc_has_a_plain_body_and_ends_at_its_delimiter() {
    assert_eq!(
        bash("cat <<EOF\nbody # no 'x\nEOF\necho after # yes\n"),
        "cat «O:<<EOF»\nbody # no 'x\n«O:EOF»\necho after «C:# yes»\n"
    );
    // A program for another interpreter, with a `#` and one quote; the line behind it is code.
    assert_eq!(
        bash("python3 - <<'PY'\nimport os # it's\nPY\necho \"done\"\n"),
        "python3 - «O:<<'PY'»\nimport os # it's\n«O:PY»\necho «S:\"done\"»\n"
    );
    assert_eq!(
        bash("cat <<A <<B\na\nA\nb\nB\necho ok # c\n"),
        "cat «O:<<A» «O:<<B»\na\n«O:A»\nb\n«O:B»\necho ok «C:# c»\n"
    );
}

/// The shown text has a tab as spaces (D110), so a lexer of the shown text would not find this
/// end: bash takes only tabs away before the delimiter of `<<-`.
#[test]
fn a_heredoc_with_a_dash_ends_at_a_delimiter_behind_tabs() {
    assert_eq!(
        bash("cat <<-'E' | sed s/a/b/ > out\n\tbody\n\tE\necho 'x'\n"),
        "cat «O:<<-'E'» «O:|» sed s/a/b/ «O:>» out\n        body\n«O:        E»\necho «S:'x'»\n"
    );
    // Behind spaces it is no delimiter, and without the dash not behind tabs either.
    let spaces = bash("cat <<-E\n  E\necho 'x'\n");
    assert_eq!(spaces, "cat <<-E\n  E\necho 'x'\n");
    let no_dash = bash("cat <<E\n\tE\necho 'x'\n");
    assert_eq!(no_dash, "cat <<E\n        E\necho 'x'\n");
}

#[test]
fn an_arithmetic_expression_is_no_code() {
    assert_eq!(
        bash("x=$(( (1 + 2) << $y )); (( i++ )); for ((i=0; i<3; i++)); do :; done # c\n"),
        "x=«V:$((» (1 + 2) << «V:$y» «V:))»«O:;» «O:((» i++ «O:));» «K:for» \
         «O:((»i=0; i<3; i++«O:));» «K:do» :«O:;» «K:done» «C:# c»\n"
    );
    // Two `(` that are no arithmetic: a substitution with subshells in it.
    assert_eq!(
        bash("y=$((echo a); (echo b)) # c\n"),
        "y=«V:$(»«O:(»echo a«O:);» «O:(»echo b«O:)»«V:)» «C:# c»\n"
    );
}

#[test]
fn where_the_lexer_cannot_know_everything_from_there_on_is_plain() {
    // A string without an end: from its quote on. What was before keeps its kind.
    assert_eq!(
        bash("echo ok # c\necho \"open\n# no\necho 'x'\n"),
        "echo ok «C:# c»\necho \"open\n# no\necho 'x'\n"
    );
    // A substitution without an end, with a whole string in it: from the substitution on.
    assert_eq!(
        bash("a='b' # c\nx=$(echo \"y\" # d\n"),
        "a=«S:'b'» «C:# c»\nx=$(echo \"y\" # d\n"
    );
    // A heredoc without its delimiter: from its operator on.
    assert_eq!(
        bash("echo ok; cat <<EOF # c\nnever ends\n"),
        "echo ok«O:;» cat <<EOF # c\nnever ends\n"
    );
    assert_eq!(bash("echo ok; cat <<EOF"), "echo ok«O:;» cat <<EOF");
    // A `case` inside a substitution: only a parser knows which `)` closes it.
    assert_eq!(
        bash("echo ok # c\necho $(case x in a) ;; esac) # d\necho 'after'\n"),
        "echo ok «C:# c»\necho «V:$(»case x in a) ;; esac) # d\necho 'after'\n"
    );
    // Outside a substitution a `case` is read.
    assert!(bash("case x in a) ;; esac # d\n").ends_with("«K:esac» «C:# d»\n"));
}

#[test]
fn nesting_deeper_than_the_limit_is_plain_from_there_on() {
    let nested = |n: usize| format!("echo {}x{} # c\n", "$(".repeat(n), ")".repeat(n));
    let closed = format!("«V:{}» «C:# c»\n", ")".repeat(32));
    assert!(bash(&nested(32)).ends_with(&closed));
    let open = "$(".repeat(32);
    let rest = ")".repeat(33);
    assert_eq!(bash(&nested(33)), format!("echo «V:{open}»$(x{rest} # c\n"));
}

/// A carriage return is a character like any other for the shell, so `then\r` is no reserved
/// word. Nothing is one by mistake, and a heredoc ends where bash ends it.
#[test]
fn a_carriage_return_is_part_of_its_word() {
    assert_eq!(
        bash("if x; then\r\n  y # c\r\nfi\r\n"),
        "«K:if» x«O:;» then\\r\n  y «C:# c\\r»\nfi\\r\n"
    );
    assert_eq!(
        bash("cat <<E\r\nbody\r\nE\r\necho 'x'\r\n"),
        "cat «O:<<E\\r»\nbody\\r\n«O:E\\r»\necho «S:'x'»\\r\n"
    );
    // The delimiter has none, and the line has one: bash does not end the heredoc there.
    assert_eq!(bash("cat <<E\nbody\nE\r\n"), "cat <<E\nbody\nE\\r\n");
}

#[test]
fn sh_has_no_words_and_no_strings_of_bash_only() {
    let sh = |text: &str| marked(Dialect::Sh, text);
    assert_eq!(
        sh("function f { [[ x ]]; } # c\n"),
        "function f { [[ x ]]«O:;» «K:}» «C:# c»\n"
    );
    // Inside `${ }` in double quotes a single quote is a character for sh, and a quote for bash.
    assert_eq!(
        sh("echo \"${b:-it's}\" # c\n"),
        "echo «S:\"»«V:${b:-it's}»«S:\"» «C:# c»\n"
    );
    assert_eq!(
        bash("echo \"${b:-it's}\" # c\n"),
        "echo \"${b:-it's}\" # c\n"
    );
    // `$'` begins no string with backslashes: the `'` behind the backslash ends it.
    assert_eq!(sh("echo $'a\\' # c\n"), "echo $«S:'a\\'» «C:# c»\n");
    assert_eq!(
        sh("if x; then echo \"$y\"; fi\n"),
        "«K:if» x«O:;» «K:then» echo «S:\"»«V:$y»«S:\"»«O:;» «K:fi»\n"
    );
}
