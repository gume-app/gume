//! `gume-assistant`: an assistant starts it and speaks MCP over stdin and
//! stdout, and it passes each tool call to the open editor. It keeps nothing
//! and never opens the person's files.

mod calls;
mod editor;
mod mcp;
mod tools;

use std::io::{self, BufRead, Write};

/// The longest line taken from either side.
const MAX_LINE: usize = 1 << 20;

enum Line {
    Text(Vec<u8>),
    TooLong,
}

/// The next line, without keeping more than `MAX_LINE` of it.
fn next_line(input: &mut impl BufRead) -> io::Result<Option<Line>> {
    let (mut line, mut length) = (Vec::new(), 0);
    loop {
        let bytes = match input.fill_buf() {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            bytes => bytes?,
        };
        if bytes.is_empty() && length == 0 {
            return Ok(None);
        }
        let end = bytes.iter().position(|byte| *byte == b'\n');
        let part = &bytes[..end.unwrap_or(bytes.len())];
        length += part.len();
        if length < MAX_LINE {
            line.extend_from_slice(part);
        } else {
            line = Vec::new();
        }
        let used = end.map_or(part.len(), |end| end + 1);
        let over = end.is_some() || used == 0;
        input.consume(used);
        if over {
            return Ok(Some(if length < MAX_LINE { Line::Text(line) } else { Line::TooLong }));
        }
    }
}

/// Writes one message. With nobody left to read it there is nothing to do.
fn send(message: &serde_json::Value) {
    let line = format!("{message}\n");
    let mut out = io::stdout().lock();
    if out.write_all(line.as_bytes()).and_then(|()| out.flush()).is_err() {
        std::process::exit(0);
    }
}

fn main() {
    // A call lost in a dead thread would never be answered. The assistant
    // starts the helper again when it exits.
    std::panic::set_hook(Box::new(|panic| {
        eprintln!("gume-assistant: {panic}");
        std::process::exit(1);
    }));
    let mut session = mcp::Session::default();
    let mut input = io::stdin().lock();
    while let Ok(Some(line)) = next_line(&mut input) {
        let answer = match line {
            Line::Text(line) => session.handle(&line),
            Line::TooLong => Some(mcp::too_long()),
        };
        if let Some(answer) = answer {
            send(&answer);
        }
    }
    // The assistant is gone: calls still waiting end here, with the process.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_split_and_limited() {
        let long = "x".repeat(MAX_LINE);
        let fits = "y".repeat(MAX_LINE - 1);
        let text = format!("one\n\n{long}\n{fits}\nlast");
        let mut input = io::BufReader::with_capacity(7, text.as_bytes());
        let mut next = || match next_line(&mut input).unwrap() {
            Some(Line::Text(line)) => Some(String::from_utf8(line).unwrap()),
            Some(Line::TooLong) => Some("too long".into()),
            None => None,
        };
        assert_eq!(next().as_deref(), Some("one"));
        assert_eq!(next().as_deref(), Some(""));
        assert_eq!(next().as_deref(), Some("too long"));
        assert_eq!(next(), Some(fits));
        assert_eq!(next().as_deref(), Some("last"));
        assert_eq!(next(), None);
    }
}
