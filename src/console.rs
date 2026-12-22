//! The text the user types: a line editor, and the prompt of the console with its history and
//! its completion.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::protocol::Request;

/// A line of text, and the cursor in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineEdit {
    chars: Vec<char>,
    cursor: usize,
}

impl LineEdit {
    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    /// The text before and after the cursor.
    pub fn split(&self) -> (String, String) {
        let (before, after) = self.chars.split_at(self.cursor);
        (before.iter().collect(), after.iter().collect())
    }

    pub fn set(&mut self, text: &str) {
        self.chars = text.chars().collect();
        self.cursor = self.chars.len();
    }

    pub fn clear(&mut self) {
        self.set("");
    }

    /// Handle a key: whether it was one of the editor.
    pub fn key(&mut self, key: KeyEvent) -> bool {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('a') if control => self.cursor = 0,
            KeyCode::Char('e') if control => self.cursor = self.chars.len(),
            KeyCode::Char('u') if control => {
                self.chars.drain(..self.cursor);
                self.cursor = 0;
            }
            KeyCode::Char('w') if control => {
                let mut start = self.cursor;
                while start > 0 && self.chars[start - 1] == ' ' {
                    start -= 1;
                }
                while start > 0 && self.chars[start - 1] != ' ' {
                    start -= 1;
                }
                self.chars.drain(start..self.cursor);
                self.cursor = start;
            }
            KeyCode::Char(_) if control => return false,
            KeyCode::Char(c) => {
                self.chars.insert(self.cursor, c);
                self.cursor += 1;
            }
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.chars.remove(self.cursor);
            }
            KeyCode::Delete if self.cursor < self.chars.len() => {
                self.chars.remove(self.cursor);
            }
            KeyCode::Backspace | KeyCode::Delete => {}
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.chars.len()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.chars.len(),
            _ => return false,
        }
        true
    }
}

/// A request of the console, and its reply once there is one.
#[derive(Clone, Debug)]
pub struct Exchange {
    pub asked: String,
    /// The text of the reply, and whether it succeeded.
    pub reply: Option<(String, bool)>,
}

/// The console: its prompt, what was asked, and how far up the user scrolled.
#[derive(Clone, Debug, Default)]
pub struct Console {
    pub line: LineEdit,
    pub exchanges: Vec<Exchange>,
    /// The lines scrolled up from the end.
    pub scroll: usize,
    history: Vec<String>,
    /// Where the arrows are in the history, from its end.
    recalled: usize,
}

/// The most exchanges kept.
const MAX_EXCHANGES: usize = 200;

impl Console {
    /// Take the line typed, and remember it.
    pub fn submit(&mut self) -> String {
        let line = self.line.text().trim().to_string();
        self.line.clear();
        self.recalled = 0;
        if !line.is_empty() && self.history.last() != Some(&line) {
            self.history.push(line.clone());
        }
        line
    }

    /// Bring back an older line, or a newer one.
    pub fn recall(&mut self, older: bool) {
        self.recalled = if older {
            (self.recalled + 1).min(self.history.len())
        } else {
            self.recalled.saturating_sub(1)
        };
        let line = match self.recalled {
            0 => String::new(),
            back => self.history[self.history.len() - back].clone(),
        };
        self.line.set(&line);
    }

    pub fn ask(&mut self, asked: String) {
        self.scroll = 0;
        self.exchanges.push(Exchange { asked, reply: None });
        if self.exchanges.len() > MAX_EXCHANGES {
            self.exchanges.remove(0);
        }
    }

    /// Record the reply to the oldest request `asked` that has none.
    pub fn answer(&mut self, asked: &str, text: String, ok: bool) {
        if let Some(exchange) = self
            .exchanges
            .iter_mut()
            .find(|e| e.reply.is_none() && e.asked == asked)
        {
            exchange.reply = Some((text, ok));
        }
    }

    /// The words that can come where the cursor is: servers, then requests, then what the
    /// request takes, which `arguments` knows.
    pub fn candidates(
        &self,
        nodes: &[String],
        arguments: impl Fn(&str, Request) -> Vec<String>,
    ) -> Vec<String> {
        let text = self.line.split().0;
        let words: Vec<&str> = text.split(' ').collect();
        let last = words.last().copied().unwrap_or_default().to_lowercase();
        let all: Vec<String> = match words.len() {
            1 => nodes.to_vec(),
            2 => Request::ALL
                .iter()
                .filter(|request| **request != Request::Hello)
                .map(|request| request.name().to_string())
                .collect(),
            3 => Request::parse(words[1])
                .map(|request| arguments(words[0], request))
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        all.into_iter()
            .filter(|word| word.to_lowercase().starts_with(&last))
            .collect()
    }

    /// Complete the word at the cursor as far as the `candidates` agree.
    pub fn complete(&mut self, candidates: &[String]) {
        let Some(first) = candidates.first() else {
            return;
        };
        let mut common: Vec<char> = first.chars().collect();
        for candidate in &candidates[1..] {
            let same = common
                .iter()
                .zip(candidate.chars())
                .take_while(|(a, b)| a.eq_ignore_ascii_case(b))
                .count();
            common.truncate(same);
        }
        let (before, after) = self.line.split();
        let start = before.rfind(' ').map_or(0, |space| space + 1);
        let mut text = format!("{}{}", &before[..start], String::from_iter(common));
        if candidates.len() == 1 {
            text.push(' ');
        }
        self.line.set(&text);
        self.line.chars.extend(after.chars());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(line: &mut LineEdit, code: KeyCode, modifiers: KeyModifiers) -> bool {
        line.key(KeyEvent::new(code, modifiers))
    }

    #[test]
    fn a_line_is_edited_at_its_cursor() {
        let mut line = LineEdit::default();
        for c in "node1 INF".chars() {
            press(&mut line, KeyCode::Char(c), KeyModifiers::NONE);
        }
        press(&mut line, KeyCode::Home, KeyModifiers::NONE);
        press(&mut line, KeyCode::Delete, KeyModifiers::NONE);
        press(&mut line, KeyCode::Char('N'), KeyModifiers::SHIFT);
        assert_eq!(line.split(), ("N".into(), "ode1 INF".into()));
        press(&mut line, KeyCode::End, KeyModifiers::NONE);
        press(&mut line, KeyCode::Char('w'), KeyModifiers::CONTROL);
        assert_eq!(line.text(), "Node1 ");
        // Ctrl-C is not text: the interface handles it
        assert!(!press(&mut line, KeyCode::Char('c'), KeyModifiers::CONTROL));
        press(&mut line, KeyCode::Char('u'), KeyModifiers::CONTROL);
        assert!(line.is_empty());
    }

    #[test]
    fn the_words_of_a_request_are_completed() {
        let nodes = ["node-a01".to_string(), "node-a02".into(), "gpu".into()];
        let arguments = |_: &str, request: Request| match request {
            Request::Ping => vec!["gpu".to_string()],
            _ => Vec::new(),
        };
        let mut console = Console::default();
        console.line.set("n");
        console.complete(&console.candidates(&nodes, arguments));
        assert_eq!(console.line.text(), "node-a0"); // as far as they agree
        console.line.set("gp");
        console.complete(&console.candidates(&nodes, arguments));
        assert_eq!(console.line.text(), "gpu ");
        console.line.set("node-a01 pi");
        console.complete(&console.candidates(&nodes, arguments));
        assert_eq!(console.line.text(), "node-a01 PING ");
        console.complete(&console.candidates(&nodes, arguments));
        assert_eq!(console.line.text(), "node-a01 PING gpu ");
        console.line.set("zzz");
        console.complete(&console.candidates(&nodes, arguments));
        assert_eq!(console.line.text(), "zzz");
    }

    #[test]
    fn the_arrows_bring_back_older_lines() {
        let mut console = Console::default();
        for line in ["a INFO", "b INFO"] {
            console.line.set(line);
            assert_eq!(console.submit(), line);
        }
        console.recall(true);
        assert_eq!(console.line.text(), "b INFO");
        console.recall(true);
        console.recall(true);
        assert_eq!(console.line.text(), "a INFO");
        console.recall(false);
        console.recall(false);
        assert_eq!(console.line.text(), "");
    }

    #[test]
    fn replies_go_to_their_request() {
        let mut console = Console::default();
        console.ask("a INFO".into());
        console.ask("b INFO".into());
        console.answer("b INFO", "{}".into(), true);
        assert!(console.exchanges[0].reply.is_none());
        assert_eq!(console.exchanges[1].reply, Some(("{}".into(), true)));
    }
}
