//! The card end of the vsmartcard `vpcd` TCP link. Each message is a two-byte big-endian length and then that
//! many bytes. A message of one byte is a control: `00` power off, `01` power on, `02` reset, `04` send the
//! Answer-to-Reset. Anything longer is a command APDU. Only `04` and commands are answered.

use std::fmt::Write as _;
use std::io::{self, Read, Write};

use crate::card::Card;

/// Bytes of a command or response shown per log line.
const SHOWN: usize = 48;

/// Upper-case hexadecimal of the first [`SHOWN`] bytes, with the whole length when there are more.
fn hex(bytes: &[u8]) -> String {
    let mut shown = String::new();
    for byte in bytes.iter().take(SHOWN) {
        // Writing to a String cannot fail.
        let _ = write!(shown, "{byte:02X}");
    }
    if bytes.len() > SHOWN {
        format!("{shown}..({} bytes)", bytes.len())
    } else {
        shown
    }
}

/// The next message, or `None` when the other end closed between messages.
fn receive(link: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut length = [0; 2];
    if link.read(&mut length[..1])? == 0 {
        return Ok(None);
    }
    link.read_exact(&mut length[1..])?;
    let mut message = vec![0; usize::from(u16::from_be_bytes(length))];
    link.read_exact(&mut message)?;
    Ok(Some(message))
}

fn send(link: &mut impl Write, message: &[u8]) -> io::Result<()> {
    let length = u16::try_from(message.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "message too long"))?;
    let mut framed = length.to_be_bytes().to_vec();
    framed.extend_from_slice(message);
    link.write_all(&framed)?;
    link.flush()
}

/// Serves `card` on `link` until the other end closes it, writing one line per command and response to `log`.
/// The log holds what the host sent, the PIN included.
///
/// # Errors
///
/// Any error of the link or the log, a message cut short among them.
pub fn serve(
    link: &mut (impl Read + Write),
    card: &mut Card,
    log: &mut impl Write,
) -> io::Result<()> {
    while let Some(message) = receive(link)? {
        match message.as_slice() {
            [control @ 0x00..=0x02] => {
                card.reset();
                writeln!(log, "-- power/reset {control}")?;
            }
            [0x04] => send(link, card.atr())?,
            [other] => writeln!(log, "-- unknown control {other:02X}")?,
            command => {
                let response = card.transmit(command);
                writeln!(log, "> {}\n< {}", hex(command), hex(&response))?;
                send(link, &response)?;
            }
        }
    }
    Ok(())
}
