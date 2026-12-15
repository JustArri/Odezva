//! Tokenization for the expression language.

use crate::Span;

/// Maximum UTF-8 byte length accepted by [`lex`].
///
/// The limit is checked before allocating the token buffer, bounding the memory
/// amplification caused by malformed sources containing very many tokens.
pub const MAX_SOURCE_BYTES: usize = 64 * 1024;

/// Kind of token recognized by [`lex`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    /// An ASCII identifier.
    Ident,
    /// A decimal numeric literal.
    Number,
    /// `+`.
    Plus,
    /// `-`.
    Minus,
    /// `$`.
    Dollar,
    /// `*`.
    Star,
    /// `/`.
    Slash,
    /// `^`.
    Caret,
    /// One or more non-line-breaking Unicode whitespace characters.
    Whitespace,
    /// `(`.
    LParen,
    /// `)`.
    RParen,
    /// `,`.
    Comma,
}

/// A token and its byte range in the source expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    /// The recognized token kind.
    pub kind: TokenKind,
    /// Half-open byte range in the source expression.
    pub span: Span,
}

impl Token {
    /// Returns the source text covered by this token.
    ///
    /// # Panics
    ///
    /// Panics if `source` is not the expression from which this token was
    /// produced, or if its byte range is otherwise invalid for `source`.
    pub fn str_from<'src>(&self, source: &'src str) -> &'src str {
        &source[self.span.start..self.span.end]
    }
}

/// Broad category of a [`LexerError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LexerErrorKind {
    /// The source contains an invalid or incomplete token.
    Syntax,
    /// The source exceeds [`MAX_SOURCE_BYTES`].
    SourceLimitExceeded,
}

/// An error encountered while tokenizing an expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexerError {
    /// Machine-readable category of the failure.
    pub kind: LexerErrorKind,
    /// One-based source column at which lexing failed.
    pub column: usize,
    /// Human-readable description of the error.
    pub message: String,
}

impl std::fmt::Display for LexerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} @ column {}", self.message, self.column)
    }
}

impl std::error::Error for LexerError {}

/// Tokenizes an expression while retaining whitespace tokens and byte spans.
///
/// # Errors
///
/// Returns [`LexerError`] when the source exceeds [`MAX_SOURCE_BYTES`], contains
/// an unsupported character or line-breaking whitespace, or ends with an
/// incomplete fractional/exponent part of a numeric literal.
pub fn lex(source: &str) -> Result<Vec<Token>, LexerError> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(LexerError {
            kind: LexerErrorKind::SourceLimitExceeded,
            column: source_limit_column(source),
            message: format!("expression source exceeds maximum of {MAX_SOURCE_BYTES} UTF-8 bytes"),
        });
    }

    let mut tokens = Vec::new();
    let mut pos = 0;

    while let Some(ch) = next_char(pos, source) {
        let (kind, start, end) = match ch {
            _ if is_line_break(ch) => {
                return Err(LexerError {
                    kind: LexerErrorKind::Syntax,
                    column: column(pos, source),
                    message: "line breaks are not allowed in expressions".into(),
                });
            }
            _ if ch.is_whitespace() => {
                let start = pos;
                pos = lex_whitespace(start, source);
                (TokenKind::Whitespace, start, pos)
            }
            _ if ch.is_ascii_alphabetic() => {
                let start = pos;
                pos = lex_identifier(pos, source);
                (TokenKind::Ident, start, pos)
            }
            _ if ch.is_ascii_digit() => {
                let start = pos;
                pos = lex_number(pos, source)?;
                (TokenKind::Number, start, pos)
            }
            _ => {
                let Some(kind) = punctuation(ch) else {
                    return Err(LexerError {
                        kind: LexerErrorKind::Syntax,
                        column: column(pos, source),
                        message: "unexpected symbol".into(),
                    });
                };

                let start = pos;
                pos += ch.len_utf8();
                (kind, start, pos)
            }
        };

        tokens.push(Token {
            kind,
            span: Span { start, end },
        });
    }

    Ok(tokens)
}

/// Converts a byte position to a one-based Unicode-character column.
///
/// # Panics
///
/// Panics if `pos` is beyond `source` or is not a UTF-8 character boundary.
pub fn column(pos: usize, source: &str) -> usize {
    source[0..pos].chars().count() + 1
}

fn punctuation(ch: char) -> Option<TokenKind> {
    Some(match ch {
        '+' => TokenKind::Plus,
        '-' => TokenKind::Minus,
        '$' => TokenKind::Dollar,
        '*' => TokenKind::Star,
        '/' => TokenKind::Slash,
        '^' => TokenKind::Caret,
        '(' => TokenKind::LParen,
        ')' => TokenKind::RParen,
        ',' => TokenKind::Comma,
        _ => return None,
    })
}

fn is_line_break(ch: char) -> bool {
    matches!(
        ch,
        '\n' | '\r' | '\u{000B}' | '\u{000C}' | '\u{0085}' | '\u{2028}' | '\u{2029}'
    )
}

fn source_limit_column(source: &str) -> usize {
    debug_assert!(source.len() > MAX_SOURCE_BYTES);

    source
        .char_indices()
        .take_while(|&(start, ch)| start + ch.len_utf8() <= MAX_SOURCE_BYTES)
        .count()
        + 1
}

fn next_char(pos: usize, source: &str) -> Option<char> {
    source.get(pos..)?.chars().next()
}

fn lex_whitespace(mut pos: usize, source: &str) -> usize {
    while let Some(ch) = next_char(pos, source)
        && ch.is_whitespace()
        && !is_line_break(ch)
    {
        pos += ch.len_utf8();
    }
    pos
}

fn lex_identifier(mut pos: usize, source: &str) -> usize {
    while let Some(ch) = next_char(pos, source)
        && (ch.is_ascii_alphanumeric() || ch == '_')
    {
        pos += 1;
    }
    pos
}

fn lex_digits(mut pos: usize, source: &str) -> usize {
    while let Some(ch) = next_char(pos, source)
        && ch.is_ascii_digit()
    {
        pos += 1;
    }
    pos
}

fn lex_number(mut pos: usize, source: &str) -> Result<usize, LexerError> {
    pos = lex_digits(pos, source);

    if let Some(ch) = next_char(pos, source)
        && ch == '.'
    {
        pos += 1;

        let start = pos;
        pos = lex_digits(start, source);

        if pos == start {
            return Err(LexerError {
                kind: LexerErrorKind::Syntax,
                column: column(pos, source),
                message: "invalid numeric literal: expected fractional part".into(),
            });
        }
    }

    if let Some(ch) = next_char(pos, source)
        && matches!(ch, 'e' | 'E')
    {
        pos += 1;

        if let Some(ch) = next_char(pos, source)
            && matches!(ch, '+' | '-')
        {
            pos += 1;
        }

        let start = pos;
        pos = lex_digits(start, source);

        if pos == start {
            return Err(LexerError {
                kind: LexerErrorKind::Syntax,
                column: column(pos, source),
                message: "invalid numeric literal: expected exponent".into(),
            });
        }
    }

    Ok(pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexes_function_call_punctuation() {
        let source = "max(1, sqrt(2))";
        let kinds: Vec<_> = lex(source)
            .unwrap()
            .into_iter()
            .filter_map(|token| (token.kind != TokenKind::Whitespace).then_some(token.kind))
            .collect();

        assert_eq!(
            kinds,
            [
                TokenKind::Ident,
                TokenKind::LParen,
                TokenKind::Number,
                TokenKind::Comma,
                TokenKind::Ident,
                TokenKind::LParen,
                TokenKind::Number,
                TokenKind::RParen,
                TokenKind::RParen,
            ]
        );
    }

    #[test]
    fn rejects_every_supported_line_break() {
        for line_break in [
            '\n', '\r', '\u{000B}', '\u{000C}', '\u{0085}', '\u{2028}', '\u{2029}',
        ] {
            for (prefix, expected_column) in [("", 2), (" ", 3)] {
                let source = format!("1{prefix}{line_break}+2");
                let error = lex(&source).unwrap_err();

                assert_eq!(
                    error.column, expected_column,
                    "line break U+{:04X}",
                    line_break as u32
                );
                assert_eq!(error.message, "line breaks are not allowed in expressions");
            }
        }
    }

    #[test]
    fn accepts_non_line_breaking_unicode_whitespace() {
        for whitespace in ['\t', '\u{00A0}', '\u{2003}'] {
            let source = format!("1{whitespace}+2");
            let tokens = lex(&source).unwrap();

            assert_eq!(tokens[1].kind, TokenKind::Whitespace);
            assert_eq!(tokens[1].str_from(&source), whitespace.to_string());
        }
    }

    #[test]
    fn enforces_the_source_byte_boundary_before_tokenization() {
        let at_limit = format!("1{}", " ".repeat(MAX_SOURCE_BYTES - 1));
        assert_eq!(at_limit.len(), MAX_SOURCE_BYTES);
        assert!(lex(&at_limit).is_ok());

        let over_limit = format!("{at_limit} ");
        let error = lex(&over_limit).unwrap_err();
        assert_eq!(error.kind, LexerErrorKind::SourceLimitExceeded);
        assert_eq!(error.column, MAX_SOURCE_BYTES + 1);
    }

    #[test]
    fn source_limit_column_does_not_split_a_utf8_character() {
        let at_limit = format!("{}\u{00A0}", " ".repeat(MAX_SOURCE_BYTES - 2));
        assert_eq!(at_limit.len(), MAX_SOURCE_BYTES);
        assert!(lex(&at_limit).is_ok());

        let source = format!("{}\u{00A0}", " ".repeat(MAX_SOURCE_BYTES - 1));
        assert_eq!(source.len(), MAX_SOURCE_BYTES + 1);

        let error = lex(&source).unwrap_err();
        assert_eq!(error.kind, LexerErrorKind::SourceLimitExceeded);
        assert_eq!(error.column, MAX_SOURCE_BYTES);
    }

    #[test]
    fn rejects_multi_million_token_source_at_the_preallocation_guard() {
        let source = "+".repeat(2_000_000);
        let error = lex(&source).unwrap_err();

        assert_eq!(error.kind, LexerErrorKind::SourceLimitExceeded);
        assert_eq!(error.column, MAX_SOURCE_BYTES + 1);
    }
}
