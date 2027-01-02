//! Fault injection: rules that make the card misbehave, so that a client's error handling can be tested. There
//! are none unless a file is loaded, and nothing is random.
//!
//! One rule per line; `#` starts a comment and blank lines are skipped:
//!
//! ```text
//! <cla> <ins> <p1> <p2> <action> [skip=<n>] [times=<n>]
//! ```
//!
//! Each of the four header bytes (ISO/IEC 7816-4) is two hexadecimal digits, or `*` for any value. The action is
//! one of:
//!
//! | action | what the host gets | does the card get the command? |
//! |---|---|---|
//! | `sw <xxxx>` | the status word `xxxx` and no data | no |
//! | `delay <ms>` | the card's reply, `ms` milliseconds late | yes |
//! | `truncate <n>` | the first `n` bytes of the card's reply, `n` at least 1 | yes |
//! | `drop` | no reply: the link closes for good | no |
//! | `remove <ms>` | no reply: the link closes, and opens again after `ms` milliseconds | no |
//!
//! Every rule counts the commands its header matches. It applies from match `skip + 1` on, `times` times (every
//! time without `times`). Of the rules that apply to a command, the first in the file is the one used. A message
//! shorter than four bytes matches no rule.

use std::path::Path;
use std::time::Duration;

/// What a rule does to one command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Answer this status word; the card does not see the command.
    Status([u8; 2]),
    /// Send the card's reply this much later.
    Delay(Duration),
    /// Send only this many bytes of the card's reply.
    Truncate(usize),
    /// Close the link; the card does not see the command.
    Drop,
    /// Close the link and open it again after this long; the card does not see the command.
    Remove(Duration),
}

#[derive(Debug)]
struct Rule {
    line: usize,
    header: [Option<u8>; 4],
    fault: Fault,
    skip: u64,
    times: Option<u64>,
    matched: u64,
}

/// The rules of one run and how often each has matched. The default has none.
#[derive(Debug, Default)]
pub struct Faults {
    rules: Vec<Rule>,
}

impl Faults {
    /// The rules in the file at `path`.
    ///
    /// # Errors
    ///
    /// A message naming the file, and the line if a line is malformed.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The rules in `text`, in the format of this module. A UTF-8 byte order mark at the start is skipped.
    ///
    /// # Errors
    ///
    /// `line <n>: <what is wrong>` for the first malformed line.
    pub fn parse(text: &[u8]) -> Result<Self, String> {
        let text = text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(text);
        let mut rules = Vec::new();
        for (index, bytes) in text.split(|&b| b == b'\n').enumerate() {
            let line = index + 1;
            let refuse = |what: String| format!("line {line}: {what}");
            let text = std::str::from_utf8(bytes).map_err(|_| refuse("not UTF-8".into()))?;
            let text = text.split('#').next().unwrap_or_default();
            let mut words = text.split_whitespace().peekable();
            if words.peek().is_none() {
                continue;
            }
            rules.push(rule(line, words).map_err(refuse)?);
        }
        Ok(Self { rules })
    }

    /// Counts `command` against every rule, and returns the fault to apply to it with the line of its rule.
    pub fn next(&mut self, command: &[u8]) -> Option<(usize, Fault)> {
        let header = command.get(..4)?;
        let mut found = None;
        for rule in &mut self.rules {
            if !rule
                .header
                .iter()
                .zip(header)
                .all(|(want, got)| want.is_none_or(|want| want == *got))
            {
                continue;
            }
            rule.matched = rule.matched.saturating_add(1);
            let applies = rule.matched > rule.skip
                && rule
                    .times
                    .is_none_or(|times| rule.matched - rule.skip <= times);
            if applies && found.is_none() {
                found = Some((rule.line, rule.fault));
            }
        }
        found
    }
}

fn rule<'a>(line: usize, mut words: impl Iterator<Item = &'a str>) -> Result<Rule, String> {
    let mut header = [None; 4];
    for (byte, name) in header.iter_mut().zip(["CLA", "INS", "P1", "P2"]) {
        let word = words.next().ok_or_else(|| format!("{name} is missing"))?;
        if word != "*" {
            let value = hex(word, 2).ok_or_else(|| format!("{name} {word} is not a byte or *"))?;
            *byte = Some(value.to_be_bytes()[1]);
        }
    }
    let action = words.next().ok_or("the action is missing")?;
    let mut argument = || {
        words
            .next()
            .ok_or_else(|| format!("{action} needs a value"))
    };
    let fault = match action {
        "sw" => {
            let word = argument()?;
            let sw = hex(word, 4).ok_or_else(|| format!("{word} is not a status word"))?;
            Fault::Status(sw.to_be_bytes())
        }
        "delay" => Fault::Delay(Duration::from_millis(number(argument()?)?)),
        "truncate" => {
            let word = argument()?;
            match usize::try_from(number(word)?) {
                // `vpcd` takes an empty message for a closed link.
                Ok(0) | Err(_) => return Err(format!("cannot truncate to {word} bytes")),
                Ok(n) => Fault::Truncate(n),
            }
        }
        "drop" => Fault::Drop,
        "remove" => Fault::Remove(Duration::from_millis(number(argument()?)?)),
        _ => return Err(format!("unknown action {action}")),
    };
    let (mut skip, mut times) = (None, None);
    for word in words {
        let (slot, value) = match word.split_once('=') {
            Some(("skip", value)) => (&mut skip, value),
            Some(("times", value)) => (&mut times, value),
            _ => return Err(format!("unexpected {word}")),
        };
        if slot.replace(number(value)?).is_some() {
            return Err(format!("{word} repeats an option"));
        }
    }
    if times == Some(0) {
        return Err("times=0 would never apply".into());
    }
    Ok(Rule {
        line,
        header,
        fault,
        skip: skip.unwrap_or(0),
        times,
        matched: 0,
    })
}

/// Exactly `digits` hexadecimal digits, at most four.
fn hex(word: &str, digits: usize) -> Option<u16> {
    (word.len() == digits && word.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| u16::from_str_radix(word, 16).ok())
        .flatten()
}

/// A decimal number of digits only.
fn number(word: &str) -> Result<u64, String> {
    word.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| word.parse().ok())
        .flatten()
        .ok_or_else(|| format!("{word} is not a number"))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{Fault, Faults};

    fn parse(text: &str) -> Result<Faults, String> {
        Faults::parse(text.as_bytes())
    }

    #[test]
    fn every_action_is_read() {
        let mut faults = parse(
            "\u{FEFF}# comment\r\n\r\n00 01 * * sw 63c2 # trailing\r\n00 02 * * delay 250\n\
             00 03 * * truncate 3\n00 04 * * drop\n00 05 * * remove 1500\n",
        )
        .unwrap();
        let mut got = |ins| faults.next(&[0, ins, 0, 0]);
        assert_eq!(got(1), Some((3, Fault::Status([0x63, 0xC2]))));
        assert_eq!(got(2), Some((4, Fault::Delay(Duration::from_millis(250)))));
        assert_eq!(got(3), Some((5, Fault::Truncate(3))));
        assert_eq!(got(4), Some((6, Fault::Drop)));
        assert_eq!(
            got(5),
            Some((7, Fault::Remove(Duration::from_millis(1500))))
        );
        assert_eq!(got(6), None);
    }

    #[test]
    fn each_header_byte_is_matched() {
        let mut faults = parse("00 20 00 80 drop").unwrap();
        assert_eq!(
            faults.next(&[0x00, 0x20, 0x00, 0x80]),
            Some((1, Fault::Drop))
        );
        for other in [
            [0x10, 0x20, 0x00, 0x80],
            [0x00, 0x24, 0x00, 0x80],
            [0x00, 0x20, 0xFF, 0x80],
            [0x00, 0x20, 0x00, 0x81],
        ] {
            assert_eq!(faults.next(&other), None, "{other:02X?}");
        }
        let mut any = parse("* * * * drop").unwrap();
        assert!(any.next(&[1, 2, 3, 4, 5]).is_some());
        assert_eq!(any.next(&[1, 2, 3]), None);
    }

    #[test]
    fn skip_and_times_bound_a_rule_and_the_first_in_the_file_wins() {
        let mut faults = parse("* 20 * * sw 6982 skip=1 times=2\n* * * * sw 6F00 skip=2").unwrap();
        let lines: Vec<_> = (0..5)
            .map(|_| faults.next(&[0, 0x20, 0, 0]).map(|(line, _)| line))
            .collect();
        // The second rule counts the commands the first one took.
        assert_eq!(lines, [None, Some(1), Some(1), Some(2), Some(2)]);
    }

    #[test]
    fn a_malformed_line_is_refused_with_its_number() {
        for bad in [
            "00 20 00",
            "00 20 00 80",
            "0 20 00 80 drop",
            "+0 20 00 80 drop",
            "00 20 00 80 explode",
            "00 20 00 80 sw",
            "00 20 00 80 sw 69",
            "00 20 00 80 sw zzzz",
            "00 20 00 80 delay",
            "00 20 00 80 delay -1",
            "00 20 00 80 delay +1",
            "00 20 00 80 truncate 0",
            "00 20 00 80 remove soon",
            "00 20 00 80 drop now",
            "00 20 00 80 drop skip=x",
            "00 20 00 80 drop times=0",
            "00 20 00 80 drop skip=1 skip=2",
            "00 20 00 80 drop after=1",
        ] {
            let text = format!("# first\n00 A4 * * drop\n{bad}\n");
            let error = parse(&text).expect_err(bad);
            assert!(error.starts_with("line 3: "), "{bad}: {error}");
        }
        let error = Faults::parse(b"\n\xFF").unwrap_err();
        assert!(error.starts_with("line 2: "), "{error}");
    }
}
