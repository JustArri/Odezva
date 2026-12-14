//! Parsing from expression source into an abstract syntax tree.

pub use crate::lexer::MAX_SOURCE_BYTES;
use crate::{
    Span,
    ast::{AstNode, Atom, BinOpKind, BuiltinConst, MathFunction, UnaryOpKind, VarKind},
    lexer::{self, LexerError, Token, TokenKind, lex},
};
use std::str::FromStr;

/// Maximum depth of an AST produced by [`parse_expression`].
///
/// A leaf node has depth one. The same bound is applied to recursive grammar
/// nesting, including redundant parentheses, so parsing cannot exhaust the
/// thread stack before an AST is constructed.
pub const MAX_AST_DEPTH: usize = 256;

/// Maximum number of nodes in an AST produced by [`parse_expression`].
pub const MAX_AST_NODES: usize = 4_096;

/// Error returned when an expression cannot be tokenized or parsed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExpressionError {
    /// Tokenization failed.
    #[error(transparent)]
    Lexer(#[from] LexerError),

    /// The token sequence does not form a valid expression.
    #[error(transparent)]
    Parser(#[from] ParserError),
}

/// Broad category of a [`ParserError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParserErrorKind {
    /// The source violates the expression grammar.
    Syntax,
    /// Recursive grammar nesting or resulting AST depth exceeds
    /// [`MAX_AST_DEPTH`].
    DepthLimitExceeded,
    /// The resulting AST would contain more than [`MAX_AST_NODES`] nodes.
    NodeLimitExceeded,
}

/// A parser failure and its one-based, half-open source-column range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParserError {
    /// Machine-readable category of the failure.
    pub kind: ParserErrorKind,
    /// First source column covered by the error.
    pub column_start: usize,
    /// Column immediately after the error range.
    pub column_end: usize,
    /// Human-readable description of the error.
    pub message: String,
}

impl std::fmt::Display for ParserError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} @ columns {}:{}",
            self.message, self.column_start, self.column_end
        )
    }
}

impl std::error::Error for ParserError {}

struct ParserInput<'a> {
    tokens: &'a [Token],
    source: &'a str,
}

#[derive(Default)]
struct ParseState {
    nodes: usize,
}

struct ParsedNode {
    node: AstNode,
    depth: usize,
}

/// Parses one complete expression into an abstract syntax tree.
///
/// Invalid source is never partially accepted: every non-whitespace token must
/// belong to the returned expression.
///
/// # Errors
///
/// Returns [`ExpressionError::Lexer`] when the source exceeds
/// [`MAX_SOURCE_BYTES`] or tokenization otherwise fails, and
/// [`ExpressionError::Parser`] when the resulting tokens violate the language
/// grammar or exceed [`MAX_AST_DEPTH`] or [`MAX_AST_NODES`]. Source size is
/// checked before the lexer allocates its token buffer.
pub fn parse_expression(source: &str) -> Result<AstNode, ExpressionError> {
    let tokens = lex(source)?;
    Ok(parse_tokens(&tokens, source)?)
}

fn parse_tokens(tokens: &[Token], source: &str) -> Result<AstNode, ParserError> {
    let input = ParserInput { tokens, source };
    let mut state = ParseState::default();
    let mut pos = 0;
    let node = parse_bp(&mut pos, &input, &mut state, 0, 1)?;

    consume_whitespaces(&mut pos, &input);

    if let Some(token) = peek(pos, &input) {
        let message = match token.kind {
            TokenKind::RParen => "unexpected closing parenthesis",
            TokenKind::Comma => "unexpected comma",
            _ => "expected binary operator",
        };

        return Err(token_err(token.span, source, message));
    }

    Ok(node.node)
}

fn parse_bp(
    pos: &mut usize,
    input: &ParserInput,
    state: &mut ParseState,
    min_bp: u32,
    recursion_depth: usize,
) -> Result<ParsedNode, ParserError> {
    let was_first = *pos == 0;

    consume_whitespaces(pos, input);
    check_recursion_depth(*pos, input, recursion_depth)?;

    let token = next(pos, input, || {
        if was_first {
            "empty expression"
        } else {
            "unexpected end of input"
        }
    })?;

    let mut lhs = match token.kind {
        TokenKind::Ident => parse_identifier(token, pos, input, state, recursion_depth)?,
        TokenKind::Dollar => parse_var(pos, input, state)?,
        TokenKind::Number => create_const(token, input, state)?,
        TokenKind::Plus => parse_bp(
            pos,
            input,
            state,
            prefix_binding_power(token.kind),
            recursion_depth + 1,
        )?,
        TokenKind::Minus => {
            let operand = parse_bp(
                pos,
                input,
                state,
                prefix_binding_power(token.kind),
                recursion_depth + 1,
            )?;
            let depth = operand.depth + 1;
            register_node(state, input, token.span, depth)?;
            ParsedNode {
                node: AstNode::UnaryOp {
                    kind: UnaryOpKind::Neg,
                    node: Box::new(operand.node),
                },
                depth,
            }
        }
        TokenKind::Star | TokenKind::Slash | TokenKind::Caret => {
            return Err(token_err(
                token.span,
                input.source,
                "unexpected binary operator",
            ));
        }
        TokenKind::Whitespace => unreachable!(),
        TokenKind::LParen => {
            let node = parse_bp(pos, input, state, 0, recursion_depth + 1)?;

            consume_whitespaces(pos, input);

            let closing = next(pos, input, || "expected closing parenthesis")?;
            if closing.kind != TokenKind::RParen {
                return Err(token_err(
                    closing.span,
                    input.source,
                    "expected closing parenthesis",
                ));
            }

            node
        }
        TokenKind::RParen | TokenKind::Comma => {
            return Err(token_err(
                token.span,
                input.source,
                if token.kind == TokenKind::RParen {
                    "unexpected closing parenthesis"
                } else {
                    "unexpected comma"
                },
            ));
        }
    };

    loop {
        consume_whitespaces(pos, input);

        let Some(op_token) = peek(*pos, input) else {
            break;
        };

        let op_kind = match op_token.kind {
            TokenKind::Plus => BinOpKind::Add,
            TokenKind::Minus => BinOpKind::Sub,
            TokenKind::Star => BinOpKind::Mul,
            TokenKind::Slash => BinOpKind::Div,
            TokenKind::Caret => BinOpKind::Pow,
            TokenKind::RParen | TokenKind::Comma => break,
            _ => {
                return Err(token_err(
                    op_token.span,
                    input.source,
                    "expected binary operator",
                ));
            }
        };

        let (left_bp, right_bp) = infix_binding_power(op_token.kind);
        if left_bp < min_bp {
            break;
        }

        *pos += 1;

        let rhs = parse_bp(pos, input, state, right_bp, recursion_depth + 1)?;
        let depth = lhs.depth.max(rhs.depth) + 1;
        register_node(state, input, op_token.span, depth)?;

        lhs = ParsedNode {
            node: AstNode::BinOp {
                kind: op_kind,
                left: Box::new(lhs.node),
                right: Box::new(rhs.node),
            },
            depth,
        };
    }

    Ok(lhs)
}

fn parse_identifier(
    token: &Token,
    pos: &mut usize,
    input: &ParserInput,
    state: &mut ParseState,
    recursion_depth: usize,
) -> Result<ParsedNode, ParserError> {
    let mut opening_pos = *pos;
    consume_whitespaces(&mut opening_pos, input);

    if !matches!(peek(opening_pos, input), Some(token) if token.kind == TokenKind::LParen) {
        if let Ok(constant) = BuiltinConst::from_str(token.str_from(input.source)) {
            return parsed_atom(
                AstNode::Atom(Atom::BuiltinConst(constant)),
                token,
                input,
                state,
            );
        }

        return parsed_atom(create_param(token, input.source), token, input, state);
    }

    *pos = opening_pos + 1;
    parse_function(token, pos, input, state, recursion_depth)
}

fn parse_function(
    name_token: &Token,
    pos: &mut usize,
    input: &ParserInput,
    state: &mut ParseState,
    recursion_depth: usize,
) -> Result<ParsedNode, ParserError> {
    let name = name_token.str_from(input.source);
    let kind = MathFunction::from_str(name).map_err(|_| {
        token_err(
            name_token.span,
            input.source,
            format!("unknown function `{name}`"),
        )
    })?;
    let mut arguments = Vec::new();

    consume_whitespaces(pos, input);
    if matches!(peek(*pos, input), Some(token) if token.kind == TokenKind::RParen) {
        *pos += 1;
    } else {
        loop {
            arguments.push(parse_bp(pos, input, state, 0, recursion_depth + 1)?);
            consume_whitespaces(pos, input);

            let delimiter = next(pos, input, || "expected `,` or closing parenthesis")?;
            match delimiter.kind {
                TokenKind::Comma => {}
                TokenKind::RParen => break,
                _ => {
                    return Err(token_err(
                        delimiter.span,
                        input.source,
                        "expected `,` or closing parenthesis",
                    ));
                }
            }
        }
    }

    let expected = kind.argument_count();
    if arguments.len() != expected {
        return Err(token_err(
            name_token.span,
            input.source,
            format!(
                "function `{name}` expects {expected} argument{}, found {}",
                if expected == 1 { "" } else { "s" },
                arguments.len()
            ),
        ));
    }

    let depth = arguments
        .iter()
        .map(|argument| argument.depth)
        .max()
        .unwrap_or(0)
        + 1;
    register_node(state, input, name_token.span, depth)?;

    Ok(ParsedNode {
        node: AstNode::Function {
            kind,
            arguments: arguments
                .into_iter()
                .map(|argument| argument.node)
                .collect(),
        },
        depth,
    })
}

fn consume_whitespaces(pos: &mut usize, input: &ParserInput) {
    while is_whitespace(*pos, input.tokens) {
        *pos += 1;
    }
}

fn infix_binding_power(kind: TokenKind) -> (u32, u32) {
    match kind {
        TokenKind::Plus | TokenKind::Minus => (10, 11),
        TokenKind::Star | TokenKind::Slash => (20, 21),
        TokenKind::Caret => (41, 40),
        _ => unreachable!("binding power requested for a non-infix token"),
    }
}

fn prefix_binding_power(kind: TokenKind) -> u32 {
    match kind {
        TokenKind::Plus | TokenKind::Minus => 30,
        _ => unreachable!("binding power requested for a non-prefix token"),
    }
}

fn parse_var(
    pos: &mut usize,
    input: &ParserInput,
    state: &mut ParseState,
) -> Result<ParsedNode, ParserError> {
    let token = next(pos, input, || "expected variable identifier")?;

    if token.kind != TokenKind::Ident {
        return Err(token_err(
            token.span,
            input.source,
            "expected variable identifier",
        ));
    }

    let node = create_var(token, input.source)?;
    parsed_atom(node, token, input, state)
}

fn token_err(span: Span, source: &str, message: impl Into<String>) -> ParserError {
    ParserError {
        kind: ParserErrorKind::Syntax,
        column_start: lexer::column(span.start, source),
        column_end: lexer::column(span.end, source),
        message: message.into(),
    }
}

fn parsed_atom(
    node: AstNode,
    token: &Token,
    input: &ParserInput,
    state: &mut ParseState,
) -> Result<ParsedNode, ParserError> {
    register_node(state, input, token.span, 1)?;
    Ok(ParsedNode { node, depth: 1 })
}

fn register_node(
    state: &mut ParseState,
    input: &ParserInput,
    span: Span,
    depth: usize,
) -> Result<(), ParserError> {
    if depth > MAX_AST_DEPTH {
        return Err(limit_err(
            ParserErrorKind::DepthLimitExceeded,
            span,
            input.source,
            format!("expression exceeds maximum AST depth of {MAX_AST_DEPTH}"),
        ));
    }

    if state.nodes >= MAX_AST_NODES {
        return Err(limit_err(
            ParserErrorKind::NodeLimitExceeded,
            span,
            input.source,
            format!("expression exceeds maximum of {MAX_AST_NODES} AST nodes"),
        ));
    }

    state.nodes += 1;
    Ok(())
}

fn check_recursion_depth(
    pos: usize,
    input: &ParserInput,
    recursion_depth: usize,
) -> Result<(), ParserError> {
    if recursion_depth <= MAX_AST_DEPTH {
        return Ok(());
    }

    let end = input.source.len();
    let span = input
        .tokens
        .get(pos)
        .map(|token| token.span)
        .unwrap_or(Span { start: end, end });
    Err(limit_err(
        ParserErrorKind::DepthLimitExceeded,
        span,
        input.source,
        format!("expression exceeds maximum parse depth of {MAX_AST_DEPTH}"),
    ))
}

fn limit_err(kind: ParserErrorKind, span: Span, source: &str, message: String) -> ParserError {
    ParserError {
        kind,
        column_start: lexer::column(span.start, source),
        column_end: lexer::column(span.end, source),
        message,
    }
}

fn is_whitespace(pos: usize, tokens: &[Token]) -> bool {
    matches!(
        tokens.get(pos),
        Some(Token {
            kind: TokenKind::Whitespace,
            ..
        })
    )
}

fn next<'a, F, S>(pos: &mut usize, input: &'a ParserInput, err: F) -> Result<&'a Token, ParserError>
where
    F: FnOnce() -> S,
    S: Into<String>,
{
    let Some(token) = input.tokens.get(*pos) else {
        let end = input.source.len();
        return Err(token_err(Span { start: end, end }, input.source, err()));
    };

    *pos += 1;
    Ok(token)
}

fn peek<'a>(pos: usize, input: &'a ParserInput) -> Option<&'a Token> {
    input.tokens.get(pos)
}

fn create_param(token: &Token, source: &str) -> AstNode {
    AstNode::Atom(Atom::Param {
        name: token.str_from(source).to_owned(),
        span: token.span,
    })
}

fn create_var(token: &Token, source: &str) -> Result<AstNode, ParserError> {
    let kind = VarKind::from_str(token.str_from(source))
        .map_err(|_| token_err(token.span, source, "invalid variable"))?;
    Ok(AstNode::Atom(Atom::Var(kind)))
}

fn create_const(
    token: &Token,
    input: &ParserInput,
    state: &mut ParseState,
) -> Result<ParsedNode, ParserError> {
    let value = token
        .str_from(input.source)
        .parse::<crate::Real>()
        .map_err(|_| token_err(token.span, input.source, "numeric literal is out of range"))?;

    if !value.is_finite() {
        return Err(token_err(
            token.span,
            input.source,
            "numeric literal is out of range",
        ));
    }

    parsed_atom(AstNode::Atom(Atom::Const(value)), token, input, state)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repeated_binary(atom: &str, operator: &str, count: usize) -> String {
        std::iter::repeat_n(atom, count)
            .collect::<Vec<_>>()
            .join(operator)
    }

    fn balanced_sum(leaves: usize) -> String {
        if leaves == 1 {
            return "1".into();
        }

        let left = leaves / 2;
        let right = leaves - left;
        format!("({} + {})", balanced_sum(left), balanced_sum(right))
    }

    fn parse_source(source: &str) -> Result<AstNode, ParserError> {
        let tokens = lex(source).unwrap();
        parse_tokens(&tokens, source)
    }

    #[test]
    fn parentheses_preserve_grouping() {
        let root = parse_source("(1 + 2) * 3").unwrap();

        assert_eq!(root.normalized_text_parenthesized(), "((1) + (2)) * (3)");
    }

    #[test]
    fn nested_parentheses_are_consumed_by_their_own_group() {
        let root = parse_source("((1 + 2) * 3) ^ 2").unwrap();

        assert_eq!(
            root.normalized_text_parenthesized(),
            "(((1) + (2)) * (3)) ^ (2)"
        );
    }

    #[test]
    fn exponentiation_remains_right_associative() {
        let root = parse_source("2 ^ 3 ^ 2").unwrap();

        assert_eq!(root.normalized_text_parenthesized(), "(2) ^ ((3) ^ (2))");
    }

    #[test]
    fn parses_nested_math_functions() {
        let root = parse_source("max(sin($x), sqrt(a + 3))").unwrap();

        assert_eq!(root.normalized_text(), "max(sin($x), sqrt(a + 3))");
    }

    #[test]
    fn parses_builtin_constants_as_typed_atoms() {
        let root =
            parse_source("sin(PI / 2) + ln(E) + TAU + C_0 * sqrt(MU_0 * EPSILON_0)").unwrap();

        assert_eq!(
            root.normalized_text(),
            "sin(PI / 2) + ln(E) + TAU + C_0 * sqrt(MU_0 * EPSILON_0)"
        );
    }

    #[test]
    fn function_arguments_are_complete_expressions() {
        let root = parse_source("pow(1 + 2, 3 * 4) + abs(-5)").unwrap();

        assert_eq!(root.normalized_text(), "pow(1 + 2, 3 * 4) + abs(-5)");
    }

    #[test]
    fn rejects_unknown_functions() {
        let error = parse_source("mystery(1)").unwrap_err();

        assert_eq!(error.message, "unknown function `mystery`");
    }

    #[test]
    fn rejects_wrong_function_argument_count() {
        let error = parse_source("sin(1, 2)").unwrap_err();
        assert_eq!(error.message, "function `sin` expects 1 argument, found 2");

        let error = parse_source("max(1)").unwrap_err();
        assert_eq!(error.message, "function `max` expects 2 arguments, found 1");
    }

    #[test]
    fn rejects_missing_closing_parenthesis() {
        let error = parse_source("(1 + 2").unwrap_err();

        assert_eq!(error.message, "expected closing parenthesis");
    }

    #[test]
    fn rejects_unmatched_closing_parenthesis() {
        let error = parse_source("1 + 2)").unwrap_err();

        assert_eq!(error.message, "unexpected closing parenthesis");
    }

    #[test]
    fn rejects_empty_and_whitespace_only_expressions_without_panicking() {
        for source in ["", "   "] {
            let error = parse_source(source).unwrap_err();
            assert_eq!(error.message, "empty expression");
        }
    }

    #[test]
    fn public_entry_point_reports_lexer_and_parser_errors() {
        assert!(matches!(
            parse_expression("@"),
            Err(ExpressionError::Lexer(_))
        ));
        assert!(matches!(
            parse_expression("1 +"),
            Err(ExpressionError::Parser(ParserError {
                kind: ParserErrorKind::Syntax,
                ..
            }))
        ));
    }

    #[test]
    fn public_entry_point_exposes_the_typed_source_limit_error() {
        let source = "1".repeat(MAX_SOURCE_BYTES + 1);

        assert!(matches!(
            parse_expression(&source),
            Err(ExpressionError::Lexer(LexerError {
                kind: lexer::LexerErrorKind::SourceLimitExceeded,
                ..
            }))
        ));
    }

    #[test]
    fn rejects_overflowing_numeric_literals_but_allows_underflow() {
        let error = parse_expression("1e999").unwrap_err();
        assert!(matches!(
            error,
            ExpressionError::Parser(ParserError { message, .. })
                if message == "numeric literal is out of range"
        ));

        assert_eq!(parse_expression("1e-999").unwrap().normalized_text(), "0");
    }

    #[test]
    fn accepts_the_parse_and_ast_depth_boundary() {
        let parenthesized = format!(
            "{}1{}",
            "(".repeat(MAX_AST_DEPTH - 1),
            ")".repeat(MAX_AST_DEPTH - 1)
        );
        parse_expression(&parenthesized).unwrap();

        let powers = repeated_binary("1", " ^ ", MAX_AST_DEPTH);
        let ast = parse_expression(&powers).unwrap();
        assert!(!ast.normalized_text().is_empty());
    }

    #[test]
    fn rejects_excessive_parenthesis_and_right_associative_depth() {
        let parenthesized = format!(
            "{}1{}",
            "(".repeat(MAX_AST_DEPTH),
            ")".repeat(MAX_AST_DEPTH)
        );
        let powers = repeated_binary("1", " ^ ", MAX_AST_DEPTH + 1);

        for source in [parenthesized, powers] {
            assert!(matches!(
                parse_expression(&source),
                Err(ExpressionError::Parser(ParserError {
                    kind: ParserErrorKind::DepthLimitExceeded,
                    ..
                }))
            ));
        }
    }

    #[test]
    fn rejects_flat_left_deep_trees_at_the_depth_limit() {
        let source = repeated_binary("x", " + ", MAX_AST_DEPTH + 1);

        assert!(matches!(
            parse_expression(&source),
            Err(ExpressionError::Parser(ParserError {
                kind: ParserErrorKind::DepthLimitExceeded,
                ..
            }))
        ));
    }

    #[test]
    fn accepts_the_node_boundary_and_rejects_the_next_node() {
        let leaves = MAX_AST_NODES.div_ceil(2);
        let base = balanced_sum(leaves);
        let base_nodes = leaves * 2 - 1;
        let prefixes = MAX_AST_NODES - base_nodes;
        let at_limit = format!("{}{base}", "-".repeat(prefixes));
        let over_limit = format!("-{at_limit}");

        parse_expression(&at_limit).unwrap();
        assert!(matches!(
            parse_expression(&over_limit),
            Err(ExpressionError::Parser(ParserError {
                kind: ParserErrorKind::NodeLimitExceeded,
                ..
            }))
        ));
    }
}
