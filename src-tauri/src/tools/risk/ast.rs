//! Normalized AST — the one shape every language's parse result is lowered
//! into, so the rule engine never learns which shell it is reading.
//!
//! The patent (S2-2) asks for nodes of `{type, name, args, position, raw}`:
//! the same rule — "download piped into an interpreter" — must fire for
//! `curl … | bash` and for `iwr … | iex` without two implementations.

use std::ops::Range;

/// Where a node starts and ends in the source, as byte offsets into the
/// script. Line/column are derived on demand so the parser does not have to
/// track them.
pub(super) type Span = Range<usize>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NodeKind {
    /// A simple command: an executable plus its arguments.
    Command,
    /// `a | b | c`.
    Pipeline,
    /// `a && b`, `a || b`, `a; b`, newline-separated.
    List,
    /// Redirection attached to a command (`>`, `>>`, `2>`, …).
    Redirect,
    /// `NAME=value` preceding a command.
    Assign,
    /// A nested construct (`if`, `for`, `while`, `case`, `function`,
    /// `( … )`, `{ … }`, subshell, pwsh script block).
    Compound,
    /// `eval "…"`, `iex "…"`, `bash -c "…"` — text that becomes code.
    DynamicExec,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ArgKind {
    /// A bare word.
    Literal,
    /// A quoted string, no expansion inside (`'…'`).
    String,
    /// A word carrying an expansion (`$x`, `$(…)`, backticks, `${…}`).
    Var,
    /// pwsh `$( … )` / bash `$( … )` — command output spliced in.
    Subst,
    /// The payload handed to an interpreter (`-c "…"`, `eval "…"`).
    SubCommand,
}

#[derive(Debug, Clone)]
pub(super) struct Arg {
    pub kind: ArgKind,
    /// The argument as written, with quotes removed.
    pub text: String,
    pub span: Span,
}

/// One node of the normalized tree.
#[derive(Debug, Clone)]
pub(super) struct Node {
    pub kind: NodeKind,
    /// Executable name for `Command` nodes (`rm`, `remove-item`), the
    /// construct keyword for `Compound` nodes (`if`, `for`), else empty.
    pub name: String,
    pub args: Vec<Arg>,
    pub span: Span,
    /// Children in source order.
    pub children: Vec<Node>,
    /// Source text of the whole node.
    pub raw: String,
}

impl Node {
    pub(super) fn new(kind: NodeKind, name: impl Into<String>, span: Span) -> Self {
        let raw = String::new();
        Node {
            kind,
            name: name.into(),
            args: Vec::new(),
            span,
            children: Vec::new(),
            raw,
        }
    }

    /// Depth of the tree below this node (a leaf is 1).
    pub(super) fn depth(&self) -> usize {
        1 + self.children.iter().map(Node::depth).max().unwrap_or(0)
    }

    /// Every command anywhere in the tree, in source order, including those
    /// inside compound constructs.
    pub(super) fn commands(&self) -> Vec<&Node> {
        let mut out = Vec::new();
        self.collect_commands(&mut out);
        out
    }

    fn collect_commands<'a>(&'a self, out: &mut Vec<&'a Node>) {
        if self.kind == NodeKind::Command {
            out.push(self);
        }
        for child in &self.children {
            child.collect_commands(out);
        }
    }

    /// This node and every descendant.
    pub(super) fn all_nodes(&self) -> Vec<&Node> {
        let mut out = vec![self];
        for child in &self.children {
            out.extend(child.all_nodes());
        }
        out
    }

}

/// Resolve a byte offset to a 1-based line and column in `src`.
pub(super) fn line_col(src: &str, at: usize) -> (usize, usize) {
    let at = at.min(src.len());
    // Snap to a char boundary.
    let mut at = at;
    while at > 0 && !src.is_char_boundary(at) {
        at -= 1;
    }
    let mut line = 1usize;
    let mut col = 0usize;
    for ch in src[..at].chars() {
        if ch == '\n' {
            line += 1;
            col = 0;
        } else {
            col += 1;
        }
    }
    (line, col + 1)
}
