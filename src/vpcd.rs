//! The card end of the vsmartcard `vpcd` TCP link. Each message is a two-byte big-endian length and then that
//! many bytes. A message of one byte is a control: `00` power off, `01` power on, `02` reset, `04` send the
//! Answer-to-Reset. Anything longer is a command APDU. Only `04` and commands are answered.
//!
//! Commands may be faulted by rule ([`crate::fault`]); a faulted one has a `!! faulted` line in the log. Closing
//! the connection is how the card leaves the reader: `vpcd` ejects it when a read or a write fails, and accepts a
//! new connection at a later check for presence (vsmartcard, `virtualsmartcard/src/vpcd/vpcd.c`).

use std::fmt::Write as _;
use std::io::{self, Read, Write};
use std::thread;
use std::time::Duration;

use crate::card::Card;
use crate::fault::{Fault, Faults};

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

/// Why [`serve_with`] returned. The caller closes the link in every case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The other end closed it.
    Closed,
    /// A rule dropped the link.
    Dropped,
    /// A rule removed the card: connect again after this long to put it back.
    Removed(Duration),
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
    serve_with(link, card, &mut Faults::default(), log).map(|_| ())
}

/// [`serve`] with `faults` applied to the commands. A rule may end it early; a removed card is reset first, as it
/// loses power.
///
/// # Errors
///
/// As [`serve`].
pub fn serve_with(
    link: &mut (impl Read + Write),
    card: &mut Card,
    faults: &mut Faults,
    log: &mut impl Write,
) -> io::Result<End> {
    while let Some(message) = receive(link)? {
        match message.as_slice() {
            [control @ 0x00..=0x02] => {
                card.reset();
                writeln!(log, "-- power/reset {control}")?;
            }
            [0x04] => send(link, card.atr())?,
            [other] => writeln!(log, "-- unknown control {other:02X}")?,
            command => {
                writeln!(log, "> {}", hex(command))?;
                let response = match faults.next(command) {
                    None => card.transmit(command),
                    Some((rule, Fault::Status(sw))) => {
                        writeln!(
                            log,
                            "!! faulted by line {rule}: status word, card not asked"
                        )?;
                        sw.to_vec()
                    }
                    Some((rule, Fault::Delay(wait))) => {
                        let response = card.transmit(command);
                        let ms = wait.as_millis();
                        writeln!(log, "!! faulted by line {rule}: reply delayed {ms} ms")?;
                        thread::sleep(wait);
                        response
                    }
                    Some((rule, Fault::Truncate(keep))) => {
                        let mut response = card.transmit(command);
                        let whole = response.len();
                        response.truncate(keep);
                        let sent = response.len();
                        writeln!(
                            log,
                            "!! faulted by line {rule}: reply truncated, {sent} of {whole} bytes"
                        )?;
                        response
                    }
                    Some((rule, Fault::Drop)) => {
                        writeln!(
                            log,
                            "!! faulted by line {rule}: link dropped, card not asked"
                        )?;
                        return Ok(End::Dropped);
                    }
                    Some((rule, Fault::Remove(away))) => {
                        let ms = away.as_millis();
                        writeln!(
                            log,
                            "!! faulted by line {rule}: card removed for {ms} ms, card not asked"
                        )?;
                        card.reset();
                        return Ok(End::Removed(away));
                    }
                };
                writeln!(log, "< {}", hex(&response))?;
                send(link, &response)?;
            }
        }
    }
    Ok(End::Closed)
}
