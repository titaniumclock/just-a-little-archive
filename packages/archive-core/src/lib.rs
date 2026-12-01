use std::fmt;

use serde::{Deserialize, Serialize};

pub const MAX_NICKNAME_CHARS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArcadeGameId {
    Maze,
    Blockheads,
}

impl ArcadeGameId {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Maze => "maze",
            Self::Blockheads => "blockheads",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Maze => "초코미로",
            Self::Blockheads => "블록헤즈 클래식",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArcadeEvaluation {
    pub score: u32,
    pub stage_reached: u32,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArcadeError {
    InvalidRun(String),
}

impl fmt::Display for ArcadeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRun(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for ArcadeError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmptyNicknameError;

impl fmt::Display for EmptyNicknameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "nickname must contain 1 to 12 non-control characters")
    }
}

impl std::error::Error for EmptyNicknameError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Nickname(String);

impl Nickname {
    pub fn parse(raw: &str) -> Result<Self, EmptyNicknameError> {
        let normalized = sanitize_nickname_text(raw);
        if normalized.is_empty() {
            return Err(EmptyNicknameError);
        }
        Ok(Self(normalized))
    }

    pub fn parse_or_default(raw: Option<&str>, fallback: &str) -> Self {
        let Some(input) = raw else {
            return Self(fallback.to_owned());
        };
        let normalized = sanitize_nickname_text(input);
        if normalized.is_empty() {
            return Self(fallback.to_owned());
        }
        Self(normalized)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

pub fn sanitize_nickname_text(raw: &str) -> String {
    let mut collapsed = String::with_capacity(raw.len());
    let mut prev_space = false;

    for ch in raw.chars() {
        if ch.is_whitespace() {
            if !prev_space && !collapsed.is_empty() {
                collapsed.push(' ');
                prev_space = true;
            }
            continue;
        }
        if ch.is_control() {
            continue;
        }
        collapsed.push(ch);
        prev_space = false;
    }

    collapsed.trim().chars().take(MAX_NICKNAME_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nickname_sanitizes_control_chars_whitespace_and_length() {
        let parsed = Nickname::parse("  뚱이\t\n초코   판매왕123456  ").expect("valid nickname");
        assert_eq!(parsed.as_str(), "뚱이 초코 판매왕123");
        assert!(Nickname::parse(" \t\r\n ").is_err());
        assert_eq!(Nickname::parse_or_default(Some("  "), "익명").as_str(), "익명");
    }
}
