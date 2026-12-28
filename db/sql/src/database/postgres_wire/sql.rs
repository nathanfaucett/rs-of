use sqlparser::{
    dialect::PostgreSqlDialect,
    keywords::Keyword,
    tokenizer::{Token, Tokenizer, Word},
};

use crate::{Error, ErrorKind};

pub enum Command {
    Empty,
    Begin,
    Commit,
    Rollback,
    Select,
    Insert,
}

pub fn command(sql: &str) -> Result<Command, Error> {
    let tokens = Tokenizer::new(&PostgreSqlDialect {}, sql)
        .tokenize()
        .map_err(|error| Error::new(ErrorKind::Validation, error.to_string()))?;
    let tokens: Vec<_> = tokens
        .iter()
        .filter(|token| !matches!(token, Token::Whitespace(_)))
        .collect();
    let tokens = tokens.strip_suffix(&[&Token::SemiColon]).unwrap_or(&tokens);
    if tokens.is_empty() {
        return Ok(Command::Empty);
    }
    let [Token::Word(first), remaining @ ..] = tokens else {
        return Err(unsupported());
    };
    if first.quote_style.is_some() {
        return Err(unsupported());
    }
    match (first.keyword, remaining) {
        (Keyword::BEGIN, []) => Ok(Command::Begin),
        (Keyword::COMMIT, []) => Ok(Command::Commit),
        (Keyword::ROLLBACK, []) => Ok(Command::Rollback),
        (Keyword::SELECT, [columns @ .., from, table])
            if keyword(from, Keyword::FROM) && identifier(table) && list(columns, identifier) =>
        {
            Ok(Command::Select)
        }
        (Keyword::INSERT, [into, table, Token::LParen, fields @ .., Token::RParen])
            if keyword(into, Keyword::INTO) && identifier(table) && insert_fields(fields) =>
        {
            Ok(Command::Insert)
        }
        _ => Err(unsupported()),
    }
}

fn insert_fields(tokens: &[&Token]) -> bool {
    let Some(separator) = tokens
        .windows(3)
        .position(|window| matches!(window, [Token::RParen, values, Token::LParen] if keyword(values, Keyword::VALUES)))
    else {
        return false;
    };
    list(&tokens[..separator], identifier) && list(&tokens[separator + 3..], literal)
}

fn list(tokens: &[&Token], item: fn(&Token) -> bool) -> bool {
    if tokens.is_empty() || tokens.len() > 31 || tokens.len().is_multiple_of(2) {
        return false;
    }
    tokens.iter().enumerate().all(|(index, token)| {
        if index.is_multiple_of(2) {
            item(token)
        } else {
            matches!(token, Token::Comma)
        }
    })
}

fn keyword(token: &Token, keyword: Keyword) -> bool {
    matches!(token, Token::Word(word) if word.quote_style.is_none() && word.keyword == keyword)
}

fn identifier(token: &Token) -> bool {
    matches!(token, Token::Word(Word { quote_style: None, value, .. })
        if value.len() <= 63 && value.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'))
}

fn literal(token: &Token) -> bool {
    match token {
        Token::SingleQuotedString(_) => true,
        Token::Number(number, false) => number.parse::<i64>().is_ok(),
        _ => [Keyword::NULL, Keyword::TRUE, Keyword::FALSE]
            .into_iter()
            .any(|value| keyword(token, value)),
    }
}

fn unsupported() -> Error {
    Error::new(
        ErrorKind::Unsupported,
        "statement outside the PostgreSQL wire subset",
    )
}
