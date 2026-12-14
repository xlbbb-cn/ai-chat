//! A bash parser with error recovery, written for the risk gate.
//!
//! Why hand-written: the gate needs three things no regex pass gives — token
//! boundaries (so `Format-Table` and a comment saying `mkfs` are not
//! commands), the *structure* of a script (so `curl … | bash` is a pipeline
//! and not two substrings), and a way to keep going after the first error so
//! the model gets every defect in one round. The grammar covered is the one
//! Agent-written scripts actually use: lists, pipelines, simple commands with
//! redirects and assignments, `if/elif/else`, `for`, `while`, `until`, `case`,
//! functions, subshells, arithmetic, brace groups and command substitution.
//!
//! Recovery: on an error the parser records it and skips to the next command
//! boundary (`;`, `&&`, `||`, a newline, or the closing keyword of the
//! enclosing construct). The tree it returns after errors is for locating
//! context only — the gate refuses the script and never scores it.

use super::ast::{Arg, ArgKind, Node, NodeKind, Span};

/// A lexical token with its byte span.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Tok {
    pub kind: TokKind,
    pub text: String,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TokKind {
    /// A word: `rm`, `-rf`, `~`, `"a b"` (quotes already removed).
    Word,
    /// `|`, `&&`, `||`, `;`, `\n`, `&` — separates commands.
    Op,
    /// `<`, `>`, `>>`, `2>&1` — redirection.
    Redir,
    /// A here-document announcement (`<<EOF`). The body is consumed by the
    /// lexer and attached as the next token's text.
    Heredoc,
    /// A reserved word at command position: `if`, `then`, `fi`, `for`, `do`,
    /// `done`, `while`, `until`, `case`, `esac`, `in`, `function`, `{`, `}`,
    /// `(`, `)`, `[[`, `]]`, `((`, `))`, `!`.
    Keyword,
    Eof,
}

/// A parse error with the shell's vocabulary for what went wrong.
#[derive(Debug, Clone)]
pub(crate) struct ParseError {
    pub span: Span,
    /// `unexpected_eof`, `unexpected_token`, `unclosed_quote`, `unclosed_heredoc`,
    /// `unclosed_subshell`, `mismatched_keyword`, `bad_redirect`.
    pub(crate) error_type: &'static str,
    pub message: String,
    /// What the parser wanted at this position.
    pub(crate) expected: &'static str,
}

pub(super) struct Parser<'a> {
    src: &'a str,
    toks: Vec<Tok>,
    pos: usize,
    pub errors: Vec<ParseError>,
    /// Closing keywords that end the current construct; a stray one is a
    /// mismatch.
    stop: Vec<&'static str>,
}

pub(super) fn parse(src: &str) -> (Node, Vec<ParseError>) {
    // Re-entrant: `lift_wrappers` parses `$(…)` and `-c "…"` payloads, and a
    // payload may contain another. The depth guard bounds that recursion so
    // a nested or self-referential payload cannot exhaust the stack.
    REPARSE_DEPTH.with(|d| d.set(d.get() + 1));
    let result = parse_inner(src);
    REPARSE_DEPTH.with(|d| d.set(d.get() - 1));
    result
}

thread_local! {
    static REPARSE_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Deepest `$(…)` / `-c` nesting the commands are lifted through. Beyond it
/// the payload is left as an argument (still scored as `Subst`, which the
/// anomaly rules read).
const MAX_REPARSE_DEPTH: usize = 8;

fn parse_inner(src: &str) -> (Node, Vec<ParseError>) {
    let (toks, lex_errors) = lex(src);
    let mut p = Parser {
        src,
        toks,
        pos: 0,
        errors: lex_errors,
        stop: Vec::new(),
    };
    let root = p.parse_list(&[]);
    p.skip_to_end();
    (root, p.errors)
}

// ─── Lexer ───────────────────────────────────────────────────────────────────

fn lex(src: &str) -> (Vec<Tok>, Vec<ParseError>) {
    let b = src.as_bytes();
    let n = b.len();
    let mut toks = Vec::new();
    let mut errors = Vec::new();
    let mut i = 0usize;
    // Here-document announcements waiting for their body, in order.
    let mut pending: Vec<(String, bool, usize)> = Vec::new();

    while i < n {
        let c = b[i];
        // Blank space.
        if c == b' ' || c == b'\t' || c == b'\r' {
            i += 1;
            continue;
        }
        // Line continuation.
        if c == b'\\' && i + 1 < n && (b[i + 1] == b'\n' || b[i + 1] == b'\r') {
            i += 2;
            continue;
        }
        // Comment.
        if c == b'#' && starts_comment(b, i, &toks) {
            while i < n && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Newline: ends a command, and starts here-document bodies.
        if c == b'\n' {
            i += 1;
            for (terminator, strip_tabs, at) in std::mem::take(&mut pending) {
                let (next, ok) = read_heredoc_body(src, i, &terminator, strip_tabs);
                if !ok {
                    errors.push(ParseError {
                        span: at..at + 2,
                        error_type: "unclosed_heredoc",
                        message: format!("here-document delimiter `{terminator}` was never found"),
                        expected: "a line containing only the delimiter",
                    });
                }
                i = next;
            }
            toks.push(Tok {
                kind: TokKind::Op,
                text: "\n".to_string(),
                span: i - 1..i,
            });
            continue;
        }

        let start = i;
        // Operators.
        if is_negation(b, i) {
            i += 1;
            toks.push(Tok {
                kind: TokKind::Keyword,
                text: "!".to_string(),
                span: start..i,
            });
            continue;
        }
        if let Some((text, kind)) = operator_at(b, i) {
            i += text.len();
            // `<<` announces a here-document: read its delimiter now.
            if kind == TokKind::Heredoc {
                let (delim, strip_tabs, next) = read_heredoc_delim(src, i);
                if delim.is_empty() {
                    errors.push(ParseError {
                        span: start..i,
                        error_type: "bad_redirect",
                        message: "here-document needs a delimiter after `<<`".to_string(),
                        expected: "a delimiter word after <<",
                    });
                } else {
                    pending.push((delim, strip_tabs, start));
                    i = next;
                }
                toks.push(Tok {
                    kind: TokKind::Heredoc,
                    text: "<<".to_string(),
                    span: start..i,
                });
            } else {
                toks.push(Tok {
                    kind,
                    text: text.to_string(),
                    span: start..i,
                });
            }
            continue;
        }

        // A word.
        let (text, next, closed) = read_word(src, i);
        if !closed {
            errors.push(ParseError {
                span: start..next,
                error_type: "unclosed_quote",
                message: "quoted word is missing its closing quote".to_string(),
                expected: "the closing quote",
            });
        }
        i = next;
        let kind = if is_reserved(&text) { TokKind::Keyword } else { TokKind::Word };
        toks.push(Tok {
            kind,
            text,
            span: start..i,
        });
    }
    if !pending.is_empty() {
        for (_, _, at) in pending {
            errors.push(ParseError {
                span: at..at + 2,
                error_type: "unclosed_heredoc",
                message: "here-document body is missing: the script ends before its delimiter line".to_string(),
                expected: "the delimiter line",
            });
        }
    }
    (toks, errors)
}

/// Does `#` at `at` start a comment? Only at the start of a word.
fn starts_comment(b: &[u8], at: usize, toks: &[Tok]) -> bool {
    match toks.last() {
        None => true,
        Some(last) => {
            matches!(last.kind, TokKind::Op | TokKind::Redir | TokKind::Heredoc)
                || b.get(at.wrapping_sub(1)).is_some_and(|p| matches!(p, b' ' | b'\t' | b';' | b'(' | b'{' | b'|' | b'&'))
        }
    }
}

/// `<<`, `<<-`, `<<<`, `&&`, `||`, `;;`, `>>`, `>|`, `<&`, `>&`, `2>`, `>|`…
fn operator_at(b: &[u8], i: usize) -> Option<(&'static str, TokKind)> {
    let three = b.get(i..i + 3).and_then(|s| std::str::from_utf8(s).ok());
    if let Some("<<<") = three {
        return Some(("<<<", TokKind::Redir));
    }
    let two = b.get(i..i + 2).and_then(|s| std::str::from_utf8(s).ok());
    match two {
        Some("<<") | Some("<<-") => return Some(("<<", TokKind::Heredoc)),
        Some("&&") => return Some(("&&", TokKind::Op)),
        Some("||") => return Some(("||", TokKind::Op)),
        Some(";;") => return Some((";;", TokKind::Op)),
        Some(">>") => return Some((">>", TokKind::Redir)),
        Some(">|") => return Some((">|", TokKind::Redir)),
        Some("<&") => return Some(("<&", TokKind::Redir)),
        Some(">&") => return Some((">&", TokKind::Redir)),
        Some("[[") => return Some(("[[", TokKind::Keyword)),
        Some("]]") => return Some(("]]", TokKind::Keyword)),
        Some("((") => return Some(("((", TokKind::Keyword)),
        Some("))") => return Some(("))", TokKind::Keyword)),
        _ => {}
    }
    match b.get(i) {
        Some(b'|') => Some(("|", TokKind::Op)),
        Some(b';') => Some((";", TokKind::Op)),
        Some(b'&') => Some(("&", TokKind::Op)),
        Some(b'>') => Some((">", TokKind::Redir)),
        Some(b'<') => Some(("<", TokKind::Redir)),
        Some(b'(') => Some(("(", TokKind::Keyword)),
        Some(b')') => Some((")", TokKind::Keyword)),
        Some(b'{') => Some(("{", TokKind::Keyword)),
        Some(b'}') => Some(("}", TokKind::Keyword)),
        _ => None,
    }
}

/// Is the `!` at `i` a reserved word (followed by space/tab or end of input)?
fn is_negation(b: &[u8], i: usize) -> bool {
    b.get(i) == Some(&b'!') && b.get(i + 1).is_none_or(|c| *c == b' ' || *c == b'\t')
}

const RESERVED: &[&str] = &[
    "if", "then", "elif", "else", "fi", "for", "do", "done", "while", "until", "case", "esac",
    "in", "function", "time", "coproc",
];

fn is_reserved(word: &str) -> bool {
    RESERVED.contains(&word)
}

/// Read one word from `i`, honouring quotes and backslash escapes. Returns
/// (text, next index, closed).
fn read_word(src: &str, start: usize) -> (String, usize, bool) {
    let b = src.as_bytes();
    let n = b.len();
    let mut text = String::new();
    let mut i = start;
    let closed = true;
    while i < n {
        let c = b[i];
        // `(` and `)` are operators in command position: `f() { … }` is a
        // function header and `(rm x)` a subshell, never the word `f()` or
        // the path `/etc)`. Quoted or escaped parentheses never reach here.
        if matches!(c, b' ' | b'\t' | b'\r' | b'\n' | b'|' | b';' | b'&' | b'<' | b'>' | b'(' | b')') {
            break;
        }
        if c == b'\\' && i + 1 < n {
            text.push(b[i + 1] as char);
            i += 2;
            continue;
        }
        if c == b'\'' {
            // `$'…'` (ANSI-C quoting) honours backslash escapes; a plain `'…'`
            // does not, so `'C:\'` is closed while `$'it\'s'` continues.
            if i > start && b[i - 1] == b'$' {
                let mut j = i + 1;
                let mut done = false;
                while j < n {
                    if b[j] == b'\\' && j + 1 < n {
                        text.push(b[j + 1] as char);
                        j += 2;
                        continue;
                    }
                    if b[j] == b'\'' {
                        done = true;
                        j += 1;
                        break;
                    }
                    let step = src[j..].chars().next().map_or(1, char::len_utf8);
                    text.push_str(&src[j..j + step]);
                    j += step;
                }
                i = j;
                if !done {
                    let rest_end = src[j..].find('\n').map_or(n, |r| j + r);
                    text.push_str(&src[j..rest_end]);
                    return (text, rest_end, false);
                }
                continue;
            }
            match src[i + 1..].find('\'') {
                Some(rel) => {
                    text.push_str(&src[i + 1..i + 1 + rel]);
                    i += rel + 2;
                }
                None => {
                    // Stop at the end of the line: a quote left open there is
                    // one error, and the rest of the script can still be read.
                    let rest_end = src[i + 1..].find('\n').map_or(n, |r| i + 1 + r);
                    text.push_str(&src[i + 1..rest_end]);
                    return (text, rest_end, false);
                }
            }
            continue;
        }
        if c == b'"' {
            let mut j = i + 1;
            let mut done = false;
            while j < n {
                if b[j] == b'\\' && j + 1 < n {
                    text.push(b[j + 1] as char);
                    j += 2;
                    continue;
                }
                if b[j] == b'"' {
                    done = true;
                    j += 1;
                    break;
                }
                let step = src[j..].chars().next().map_or(1, char::len_utf8);
                text.push_str(&src[j..j + step]);
                j += step;
            }
            if !done {
                let rest_end = src[j..].find('\n').map_or(n, |r| j + r);
                text.push_str(&src[j..rest_end]);
                return (text, rest_end, false);
            }
            i = j;
            continue;
        }
        // `$(`, `${`, `$'`: keep the sigil and balance the bracket.
        if c == b'$' && i + 1 < n {
            if b[i + 1] == b'(' {
                let (inner, next) = read_balanced(src, i + 1, b'(', b')');
                text.push_str(&inner);
                i = next;
                continue;
            }
        }
        let ch = src[i..].chars().next().unwrap_or('\u{fffd}');
        text.push(ch);
        i += ch.len_utf8();
    }
    (text, i, closed)
}

/// Read a bracketed region starting at `open`, returning its text including
/// the brackets and the index after the matching close.
fn read_balanced(src: &str, open_at: usize, open: u8, close: u8) -> (String, usize) {
    let b = src.as_bytes();
    let n = b.len();
    let mut depth = 0usize;
    let mut i = open_at;
    while i < n {
        if b[i] == b'\\' {
            i += 2;
            continue;
        }
        if b[i] == open {
            depth += 1;
        } else if b[i] == close {
            depth -= 1;
            if depth == 0 {
                return (src[open_at..=i].to_string(), i + 1);
            }
        }
        i += 1;
    }
    (src[open_at..].to_string(), n)
}

/// `<<` was just consumed at `i`; read the delimiter.
fn read_heredoc_delim(src: &str, i: usize) -> (String, bool, usize) {
    let b = src.as_bytes();
    let mut j = i;
    let mut strip_tabs = false;
    if b.get(j) == Some(&b'-') {
        strip_tabs = true;
        j += 1;
    }
    while matches!(b.get(j), Some(b' ') | Some(b'\t')) {
        j += 1;
    }
    let quote = match b.get(j) {
        Some(&q) if q == b'\'' || q == b'"' => {
            j += 1;
            Some(q)
        }
        _ => None,
    };
    let ws = j;
    while matches!(b.get(j), Some(c) if c.is_ascii_alphanumeric() || *c == b'_') {
        j += 1;
    }
    let delim = src[ws..j].to_string();
    if let Some(q) = quote {
        if b.get(j) == Some(&q) {
            j += 1;
        }
    }
    (delim, strip_tabs, j)
}

/// Consume lines until one equals `terminator` (after optional tab strip).
fn read_heredoc_body(src: &str, start: usize, terminator: &str, strip_tabs: bool) -> (usize, bool) {
    let mut i = start;
    while i < src.len() {
        let end = src[i..].find('\n').map_or(src.len(), |r| i + r);
        let mut line = &src[i..end];
        if strip_tabs {
            line = line.trim_start_matches('\t');
        }
        if line == terminator {
            return (end.min(src.len()), true);
        }
        i = (end + 1).min(src.len());
    }
    (src.len(), false)
}

// ─── Parser ──────────────────────────────────────────────────────────────────

impl<'a> Parser<'a> {
    fn peek(&self) -> &Tok {
        self.toks.get(self.pos).unwrap_or(&EOF_TOK)
    }

    fn at(&self, pos: usize) -> &Tok {
        self.toks.get(pos).unwrap_or(&EOF_TOK)
    }

    fn advance(&mut self) -> Tok {
        let t = self.peek().clone();
        if self.pos < self.toks.len() {
            self.pos += 1;
        }
        t
    }

    fn is_op(&self, text: &str) -> bool {
        let t = self.peek();
        t.kind == TokKind::Op && t.text == text
    }

    fn is_kw(&self, text: &str) -> bool {
        let t = self.peek();
        t.kind == TokKind::Keyword && t.text == text
    }

    fn eat_op(&mut self, text: &str) -> bool {
        if self.is_op(text) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn eat_kw(&mut self, text: &str) -> bool {
        if self.is_kw(text) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn error_at(&mut self, span: Span, error_type: &'static str, message: String, expected: &'static str) {
        // An error at end of input carries the EOF token's empty span; point
        // it at the end of the last real token instead, so the report names a
        // place in the script rather than its first byte.
        let span = if span.is_empty() {
            let end = self.last_end();
            end.saturating_sub(1)..end
        } else {
            span
        };
        // Two errors at the same spot say the same thing twice.
        if self.errors.last().is_some_and(|e| e.span.start == span.start && e.error_type == error_type) {
            return;
        }
        self.errors.push(ParseError { span, error_type, message, expected });
    }

    /// Skip to the next command boundary so parsing can continue.
    fn synchronize(&mut self) {
        while self.peek().kind != TokKind::Eof {
            let t = self.peek();
            if matches!(t.kind, TokKind::Op) && matches!(t.text.as_str(), "\n" | ";" | "&&" | "||") {
                self.advance();
                return;
            }
            if t.kind == TokKind::Keyword && self.stop.contains(&t.text.as_str()) {
                return;
            }
            self.advance();
        }
    }

    fn skip_to_end(&mut self) {
        while self.peek().kind != TokKind::Eof {
            self.advance();
        }
    }

    /// Skip separators (`;`, newline, `&`). Returns whether any was seen.
    fn skip_separators(&mut self) -> bool {
        let mut any = false;
        while self.is_op(";") || self.is_op("\n") || self.is_op("&") {
            self.advance();
            any = true;
        }
        any
    }

    fn at_end_of_list(&self) -> bool {
        let t = self.peek();
        if t.kind == TokKind::Eof {
            return true;
        }
        if t.kind == TokKind::Keyword {
            return matches!(
                t.text.as_str(),
                "fi" | "done" | "esac" | "else" | "elif" | "then" | "do" | "}" | ")" | "]]" | "))"
            ) || self.stop.contains(&t.text.as_str());
        }
        false
    }

    /// list := and_or (( '&&' | '||' | ';' | '\n' ) and_or)*
    fn parse_list(&mut self, stop: &[&'static str]) -> Node {
        let start = self.peek().span.start;
        let outer = std::mem::replace(&mut self.stop, stop.to_vec());
        let mut node = Node::new(NodeKind::List, "", start..start);
        self.skip_separators();
        while !self.at_end_of_list() {
            let child = self.parse_and_or();
            node.children.push(child);
            if !self.skip_separators() {
                break;
            }
        }
        self.stop = outer;
        node.span = start..self.last_end();
        node
    }

    fn last_end(&self) -> usize {
        if self.pos == 0 {
            0
        } else {
            self.at(self.pos - 1).span.end
        }
    }

    fn parse_and_or(&mut self) -> Node {
        let start = self.peek().span.start;
        let mut parts = vec![self.parse_pipeline()];
        loop {
            if self.is_op("&&") {
                self.advance();
                self.skip_separators();
                parts.push(self.parse_pipeline());
            } else if self.is_op("||") {
                self.advance();
                self.skip_separators();
                parts.push(self.parse_pipeline());
            } else {
                break;
            }
        }
        if parts.len() == 1 {
            return parts.pop().expect("one part");
        }
        let end = parts.last().map(|p: &Node| p.span.end).unwrap_or(start);
        let mut node = Node::new(NodeKind::List, "and_or", start..end);
        node.children = parts;
        node
    }

    /// pipeline := ('!') command ('|' ('\n')* command)*
    fn parse_pipeline(&mut self) -> Node {
        let start = self.peek().span.start;
        if self.eat_kw("!") {}
        let mut parts = vec![self.parse_command()];
        while self.is_op("|") {
            self.advance();
            while self.is_op("\n") {
                self.advance();
            }
            if self.at_end_of_list() {
                self.error_at(
                    self.peek().span.clone(),
                    "unexpected_eof",
                    "a pipeline needs a command after `|`".to_string(),
                    "a command",
                );
                break;
            }
            parts.push(self.parse_command());
        }
        if parts.len() == 1 {
            return parts.pop().expect("one part");
        }
        let end = parts.last().map(|p: &Node| p.span.end).unwrap_or(start);
        let mut node = Node::new(NodeKind::Pipeline, "", start..end);
        node.children = parts;
        node
    }

    fn parse_command(&mut self) -> Node {
        let t = self.peek().clone();
        match (t.kind, t.text.as_str()) {
            (TokKind::Keyword, "if") => self.parse_if(),
            (TokKind::Keyword, "for") => self.parse_for(),
            (TokKind::Keyword, "while") => self.parse_while("while"),
            (TokKind::Keyword, "until") => self.parse_while("until"),
            (TokKind::Keyword, "case") => self.parse_case(),
            (TokKind::Keyword, "function") => self.parse_function(),
            (TokKind::Keyword, "{") => self.parse_brace_group(),
            (TokKind::Keyword, "(") => self.parse_subshell(),
            (TokKind::Keyword, "((") => self.parse_arith(),
            (TokKind::Keyword, "[[") => self.parse_double_bracket(),
            (TokKind::Keyword, k) if is_closer(k) => {
                let span = t.span.clone();
                self.error_at(
                    span.clone(),
                    "mismatched_keyword",
                    format!("`{k}` closes nothing here"),
                    "a command",
                );
                self.advance();
                self.synchronize();
                Node::new(NodeKind::Command, "", span)
            }
            (TokKind::Keyword, "then" | "do" | "else" | "elif") => {
                let span = t.span.clone();
                self.error_at(
                    span.clone(),
                    "mismatched_keyword",
                    format!("`{}` appears outside the construct it belongs to", t.text),
                    "a command",
                );
                self.advance();
                self.synchronize();
                Node::new(NodeKind::Command, "", span)
            }
            // `time cmd` / `time -p cmd`: a keyword prefix around a pipeline.
            (TokKind::Keyword, "time") => self.parse_timed_pipeline(),
            // POSIX function header: `name() { … }` / `name() compound`.
            (TokKind::Word, _) if self.at_function_header() => self.parse_function(),
            _ => self.parse_simple(),
        }
    }

    /// `word ( )` with nothing between the parentheses: a POSIX function
    /// header. `$( … )` and `( … )` are lexed with a leading operator and
    /// never look like this.
    fn at_function_header(&self) -> bool {
        self.peek().kind == TokKind::Word
            && self.at(self.pos + 1).kind == TokKind::Keyword
            && self.at(self.pos + 1).text == "("
            && self.at(self.pos + 2).kind == TokKind::Keyword
            && self.at(self.pos + 2).text == ")"
    }

    /// `time [-p] pipeline`: the keyword is a prefix, the pipeline that
    /// follows is what runs.
    fn parse_timed_pipeline(&mut self) -> Node {
        let start = self.peek().span.start;
        self.advance(); // time
        while self.is_op("-p") {
            self.advance();
        }
        let mut node = Node::new(NodeKind::Compound, "time", start..start);
        node.children.push(self.parse_pipeline());
        node.span = start..self.last_end();
        node
    }

    /// A simple command: assignments, a word, arguments, redirects.
    fn parse_simple(&mut self) -> Node {
        let start = self.peek().span.start;
        let mut assigns = Vec::new();
        let mut redirects = Vec::new();
        let mut words: Vec<Arg> = Vec::new();
        loop {
            let t = self.peek().clone();
            match t.kind {
                TokKind::Eof => break,
                TokKind::Op => break,
                TokKind::Keyword if is_closer(&t.text) => break,
                TokKind::Keyword => break,
                TokKind::Redir => {
                    self.advance();
                    let target = self.peek().clone();
                    if target.kind == TokKind::Word {
                        self.advance();
                    }
                    let mut r = Node::new(NodeKind::Redirect, t.text.clone(), t.span.clone());
                    r.args.push(Arg { kind: ArgKind::Literal, text: target.text.clone(), span: target.span.clone() });
                    redirects.push(r);
                    continue;
                }
                TokKind::Heredoc => {
                    self.advance();
                    continue;
                }
                TokKind::Word => {
                    let arg = Arg { kind: classify_arg(&t.text, &self.src[t.span.clone()]), text: t.text.clone(), span: t.span.clone() };
                    if words.is_empty() && t.text.contains('=') && !t.text.starts_with(char::is_numeric) {
                        assigns.push(arg);
                        self.advance();
                        continue;
                    }
                    words.push(arg);
                    self.advance();
                }
            }
        }
        let end = self.last_end();
        let name = words.first().map(|w| basename(&w.text)).unwrap_or_default();
        let mut node = Node::new(NodeKind::Command, name, start..end.max(start));
        node.args = words;
        for a in assigns {
            let mut an = Node::new(NodeKind::Assign, a.text.clone(), a.span.clone());
            an.args.push(a);
            node.children.push(an);
        }
        node.children.extend(redirects);
        if node.args.is_empty() && node.children.is_empty() && self.peek().kind != TokKind::Eof {
            // Nothing was consumed: whatever is here is not a command.
            let t = self.advance();
            self.error_at(t.span.clone(), "unexpected_token", format!("`{}` cannot start a command", t.text), "a command");
            self.synchronize();
        }
        node.raw = self.src[node.span.clone()].to_string();
        lift_wrappers(&mut node);
        node
    }

    fn parse_if(&mut self) -> Node {
        let start = self.peek().span.start;
        self.advance(); // if
        let mut node = Node::new(NodeKind::Compound, "if", start..start);
        node.children.push(self.parse_list(&["then"]));
        if !self.eat_kw("then") {
            self.error_at(self.peek().span.clone(), "unexpected_token", "`if` is missing `then`".to_string(), "then");
            if self.peek().kind == TokKind::Eof {
                self.errors.last_mut().map(|e| {
                    e.error_type = "unexpected_eof";
                    e
                });
            }
            self.synchronize();
            if !self.eat_kw("then") {
                node.span = start..self.last_end();
                return node;
            }
        }
        node.children.push(self.parse_list(&["elif", "else", "fi"]));
        loop {
            if self.eat_kw("elif") {
                node.children.push(self.parse_list(&["then"]));
                if !self.eat_kw("then") {
                    self.error_at(self.peek().span.clone(), "unexpected_token", "`elif` is missing `then`".to_string(), "then");
                }
                node.children.push(self.parse_list(&["elif", "else", "fi"]));
            } else {
                break;
            }
        }
        if self.eat_kw("else") {
            node.children.push(self.parse_list(&["fi"]));
        }
        if !self.eat_kw("fi") {
            let (ty, msg) = if self.peek().kind == TokKind::Eof {
                ("unexpected_eof", "`if` is never closed: the script ends before `fi`".to_string())
            } else {
                ("mismatched_keyword", "`if` is missing its closing `fi`".to_string())
            };
            self.error_at(self.peek().span.clone(), ty, msg, "fi");
            self.synchronize();
        }
        node.span = start..self.last_end();
        node
    }

    fn parse_for(&mut self) -> Node {
        let start = self.peek().span.start;
        self.advance(); // for
        let mut node = Node::new(NodeKind::Compound, "for", start..start);
        while self.peek().kind == TokKind::Word {
            node.args.push(self.word_arg());
        }
        if !self.eat_kw("in") && !self.is_op(";") && !self.is_op("\n") {
            // `for x; do` (no word list) is valid; anything else is not.
            self.error_at(self.peek().span.clone(), "unexpected_token", "`for` is missing `in` or `;` before `do`".to_string(), "in");
        } else if self.is_op(";") || self.is_op("\n") {
            self.skip_separators();
        } else {
            while self.peek().kind == TokKind::Word {
                node.args.push(self.word_arg());
            }
            self.skip_separators();
        }
        if !self.eat_kw("do") {
            let (ty, msg) = if self.peek().kind == TokKind::Eof {
                ("unexpected_eof", "`for` is never closed: the script ends before `do`".to_string())
            } else {
                ("unexpected_token", "`for` is missing `do`".to_string())
            };
            self.error_at(self.peek().span.clone(), ty, msg, "do");
        }
        node.children.push(self.parse_list(&["done"]));
        if !self.eat_kw("done") {
            let (ty, msg) = if self.peek().kind == TokKind::Eof {
                ("unexpected_eof", "`for` is never closed: the script ends before `done`".to_string())
            } else {
                ("mismatched_keyword", "`for` is missing its closing `done`".to_string())
            };
            self.error_at(self.peek().span.clone(), ty, msg, "done");
        }
        node.span = start..self.last_end();
        node
    }

    fn parse_while(&mut self, kw: &'static str) -> Node {
        let start = self.peek().span.start;
        self.advance();
        let mut node = Node::new(NodeKind::Compound, kw, start..start);
        node.children.push(self.parse_list(&["do"]));
        if !self.eat_kw("do") {
            let (ty, msg) = if self.peek().kind == TokKind::Eof {
                ("unexpected_eof", format!("`{kw}` is never closed: the script ends before `do`"))
            } else {
                ("unexpected_token", format!("`{kw}` is missing `do`"))
            };
            self.error_at(self.peek().span.clone(), ty, msg, "do");
        }
        node.children.push(self.parse_list(&["done"]));
        if !self.eat_kw("done") {
            let (ty, msg) = if self.peek().kind == TokKind::Eof {
                ("unexpected_eof", format!("`{kw}` is never closed: the script ends before `done`"))
            } else {
                ("mismatched_keyword", format!("`{kw}` is missing its closing `done`"))
            };
            self.error_at(self.peek().span.clone(), ty, msg, "done");
        }
        node.span = start..self.last_end();
        node
    }

    fn parse_case(&mut self) -> Node {
        let start = self.peek().span.start;
        self.advance();
        let mut node = Node::new(NodeKind::Compound, "case", start..start);
        node.children.push(self.parse_list(&["in"]));
        if !self.eat_kw("in") {
            self.error_at(self.peek().span.clone(), "unexpected_token", "`case` is missing `in`".to_string(), "in");
        }
        let mut closed = false;
        loop {
            self.skip_separators();
            if self.eat_kw("esac") {
                closed = true;
                break;
            }
            if self.peek().kind == TokKind::Eof {
                break;
            }
            // Skip the pattern list up to `)`.
            while !(self.is_kw(")")) && self.peek().kind != TokKind::Eof {
                self.advance();
            }
            if !self.eat_kw(")") {
                self.error_at(self.peek().span.clone(), "unexpected_eof", "`case` pattern is missing `)`".to_string(), ")");
                break;
            }
            node.children.push(self.parse_list(&[";;", "esac"]));
            self.eat_op(";;");
        }
        if !closed && !self.eat_kw("esac") {
            if self.peek().kind == TokKind::Eof {
                self.error_at(self.peek().span.clone(), "unexpected_eof", "`case` is never closed: the script ends before `esac`".to_string(), "esac");
            } else {
                self.error_at(self.peek().span.clone(), "mismatched_keyword", "`case` is missing its closing `esac`".to_string(), "esac");
            }
        }
        node.span = start..self.last_end();
        node
    }

    fn parse_function(&mut self) -> Node {
        let start = self.peek().span.start;
        let keyword_form = self.is_kw("function");
        if keyword_form {
            self.advance(); // function
        }
        let name = if self.peek().kind == TokKind::Word {
            let n = self.peek().text.clone();
            self.advance();
            n
        } else {
            self.error_at(self.peek().span.clone(), "unexpected_token", "`function` needs a name".to_string(), "a function name");
            String::new()
        };
        let mut node = Node::new(NodeKind::Compound, "function", start..start);
        node.name = name;
        // POSIX spells the header `name()`, bash also allows `function name`.
        if self.eat_kw("(") && !self.eat_kw(")") {
            self.error_at(self.peek().span.clone(), "unexpected_token", "function header is missing `)`".to_string(), ")");
        }
        self.skip_separators();
        node.children.push(self.parse_command());
        node.span = start..self.last_end();
        node
    }

    fn parse_brace_group(&mut self) -> Node {
        let start = self.peek().span.start;
        self.advance(); // {
        let mut node = Node::new(NodeKind::Compound, "brace_group", start..start);
        node.children.push(self.parse_list(&["}"]));
        if !self.eat_kw("}") {
            let (ty, msg) = if self.peek().kind == TokKind::Eof {
                ("unexpected_eof", "`{` is never closed: the script ends before `}`".to_string())
            } else {
                ("mismatched_keyword", "`{` is missing its closing `}`".to_string())
            };
            self.error_at(self.peek().span.clone(), ty, msg, "}");
        }
        node.span = start..self.last_end();
        node
    }

    fn parse_subshell(&mut self) -> Node {
        let start = self.peek().span.start;
        self.advance(); // (
        let mut node = Node::new(NodeKind::Compound, "subshell", start..start);
        node.children.push(self.parse_list(&[")"]));
        if !self.eat_kw(")") {
            let (ty, msg) = if self.peek().kind == TokKind::Eof {
                ("unexpected_eof", "`(` is never closed: the script ends before `)`".to_string())
            } else {
                ("mismatched_keyword", "`(` is missing its closing `)`".to_string())
            };
            self.error_at(self.peek().span.clone(), ty, msg, ")");
        }
        node.span = start..self.last_end();
        node
    }

    fn parse_arith(&mut self) -> Node {
        let start = self.peek().span.start;
        self.advance(); // ((
        let mut depth = 1;
        let mut node = Node::new(NodeKind::Compound, "arith", start..start);
        while self.peek().kind != TokKind::Eof && depth > 0 {
            if self.is_kw("((") {
                depth += 1;
            } else if self.is_kw("))") {
                depth -= 1;
                if depth == 0 {
                    self.advance();
                    break;
                }
            }
            self.advance();
        }
        if depth > 0 {
            self.error_at(self.peek().span.clone(), "unexpected_eof", "`((` is never closed: the script ends before `))`".to_string(), "))");
        }
        node.span = start..self.last_end();
        node
    }

    fn parse_double_bracket(&mut self) -> Node {
        let start = self.peek().span.start;
        self.advance(); // [[
        let mut depth = 1;
        let mut node = Node::new(NodeKind::Compound, "test", start..start);
        while self.peek().kind != TokKind::Eof && depth > 0 {
            if self.is_kw("[[") {
                depth += 1;
            } else if self.is_kw("]]") {
                depth -= 1;
                if depth == 0 {
                    self.advance();
                    break;
                }
            }
            self.advance();
        }
        if depth > 0 {
            self.error_at(self.peek().span.clone(), "unexpected_eof", "`[[` is never closed: the script ends before `]]`".to_string(), "]]");
        }
        node.span = start..self.last_end();
        node
    }

    fn word_arg(&mut self) -> Arg {
        let t = self.advance();
        Arg {
            kind: classify_arg(&t.text, &self.src[t.span.clone()]),
            text: t.text,
            span: t.span,
        }
    }
}

fn is_closer(k: &str) -> bool {
    matches!(k, "fi" | "done" | "esac" | "}" | ")" | "]]" | "))")
}

/// Replace a wrapped command by the command it wraps, and splice the
/// commands hidden inside `-c "…"` / `eval "…"` in as children of a
/// `DynamicExec` node so that `root.commands()` reaches them.
fn lift_wrappers(node: &mut Node) {
    if REPARSE_DEPTH.with(|d| d.get()) >= MAX_REPARSE_DEPTH {
        return;
    }
    // `echo $(rm x)` / `cat $(curl … | sh)`: the substitution is a script.
    // Parse its text and hang the commands under the command as children of a
    // `DynamicExec` node, so they are scored as what they are.
    let substs: Vec<String> = node
        .args
        .iter()
        .filter(|a| a.kind == ArgKind::Subst)
        // Only the `$(…)` form carries a script. A bare backtick in a word
        // (`Write-Host "a`"b"`) is text, and re-parsing it would re-enter on
        // the same word forever.
        .filter(|a| !a.text.contains('`') || a.text.starts_with('('))
        .map(|a| a.text.trim_start_matches('$').trim_matches(|c| c == '(' || c == ')').to_string())
        .collect();
    if !substs.is_empty() {
        let mut inner_root = Node::new(NodeKind::DynamicExec, "subst", node.span.clone());
        for code in substs {
            let (inner, _) = parse(&code);
            inner_root.children.extend(inner.children);
        }
        node.children.extend(inner_root.children);
    }
    let name = basename(&node.name);
    if let Some(code) = interp_payload(&name, &node.args) {
        let (inner, _) = parse(code);
        node.kind = NodeKind::DynamicExec;
        node.children.extend(inner.children);
        return;
    }
    if let Some(code) = eval_payload(&name, &node.args) {
        let (inner, _) = parse(&code);
        node.kind = NodeKind::DynamicExec;
        node.children.extend(inner.children);
        return;
    }
    let rest = strip_wrappers(&node.args);
    if rest.len() == node.args.len() || rest.is_empty() {
        return; // nothing to lift, or the wrapper stood alone
    }
    let lifted_name = basename(&rest[0].text);
    if WRAPPERS.contains(&lifted_name.as_str()) && interp_payload(&lifted_name, rest).is_none() {
        return; // a wrapper around a wrapper is resolved one layer per call
    }
    node.name = lifted_name;
    node.args = rest.to_vec();
}

/// `classify_arg` needs the raw slice because the token has lost its quotes.
fn classify_arg(text: &str, raw: &str) -> ArgKind {
    if raw.starts_with('\'') {
        return ArgKind::String;
    }
    // `read_word` keeps a `$(…)` or backtick substitution as one word with
    // the sigil removed, so the word is exactly the inner text in parens.
    if text.starts_with('(') && text.ends_with(')') || text.contains("$(") || text.contains('`') {
        return ArgKind::Subst;
    }
    if text.starts_with('$') || text.contains("${") {
        return ArgKind::Var;
    }
    ArgKind::Literal
}

/// Commands that run another command, and so are not the command that runs.
/// `sudo rm -rf /etc` is `rm -rf /etc` with a prefix; every rule, the
/// whitelist count and the scorer must see the `rm`. A wrapper with no
/// command after it (`env`, bare, to print the environment) stays as itself.
const WRAPPERS: &[&str] = &[
    "sudo", "doas", "env", "command", "nohup", "nice", "exec", "xargs", "builtin", "timeout",
];

/// `sudo -u root rm x` / `timeout 5 rm x` / `env A=1 rm x` / `xargs -n1 rm x`:
/// skip the wrapper, its own options and their values, and a leading run of
/// `NAME=value` assignments, to the first word that is a command.
fn strip_wrappers(args: &[Arg]) -> &[Arg] {
    let mut i = 0;
    loop {
        // Leading assignments belong to the wrapper's environment.
        while i < args.len() && args[i].text.contains('=') && !args[i].text.starts_with('-') {
            i += 1;
        }
        let Some(head) = args.get(i) else { return args };
        let name = basename(&head.text);
        if !WRAPPERS.contains(&name.as_str()) {
            return &args[i..];
        }
        let takes_value = |t: &str| {
            matches!(name.as_str(), "timeout" | "xargs" | "nice" | "sudo" | "env") && t.starts_with('-')
        };
        i += 1;
        // Walk over the wrapper's own options. `sudo -u root`, `timeout 5`
        // and `nice -n 5` take a value that must not be mistaken for the command.
        while i < args.len() && takes_value(&args[i].text) {
            let t = args[i].text.as_str();
            let takes_arg = matches!(name.as_str(), "timeout" | "nice" | "sudo" | "xargs")
                && matches!(t, "-u" | "--user" | "-n" | "-s" | "-P" | "-g" | "-C" | "-D" | "-R" | "-T" | "-p");
            i += 1;
            if takes_arg && i < args.len() {
                i += 1;
            }
        }
        // `timeout 5 rm x`: the duration is a bare word before the command.
        if matches!(name.as_str(), "timeout") && i < args.len() && !args[i].text.starts_with('-') {
            let d = &args[i].text;
            if d.chars().all(|c| c.is_ascii_digit() || c == '.' || c == 's' || c == 'm' || c == 'h') {
                i += 1;
            }
        }
        // `env A=1 rm x`: the assignments after `env` belong to it too.
        if name == "env" {
            while i < args.len() && args[i].text.contains('=') && !args[i].text.starts_with('-') {
                i += 1;
            }
        }
    }
}

/// `bash -c "rm x"` / `sh -c '…'`: the payload is code. Return the text so
/// the caller can parse it as a script of its own and splice the commands in.
fn interp_payload<'a>(name: &str, args: &'a [Arg]) -> Option<&'a str> {
    if !matches!(name, "bash" | "sh" | "zsh" | "dash" | "ksh") {
        return None;
    }
    let mut i = 1;
    while i < args.len() {
        let t = args[i].text.as_str();
        if t == "-c" {
            return args.get(i + 1).map(|a| a.text.as_str());
        }
        if !t.starts_with('-') {
            return None; // a script file, not inline code
        }
        i += 1;
    }
    None
}

/// `eval "rm x"` / `source <(rm x)`: the words are code.
fn eval_payload(name: &str, args: &[Arg]) -> Option<String> {
    if name != "eval" {
        return None;
    }
    let text = args[1..].iter().map(|a| a.text.as_str()).collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

fn basename(word: &str) -> String {
    let word = word.to_lowercase();
    match word.rfind(['/', '\\']) {
        Some(p) => word[p + 1..].to_string(),
        None => word,
    }
}

static EOF_TOK: Tok = Tok {
    kind: TokKind::Eof,
    text: String::new(),
    span: 0..0,
};
