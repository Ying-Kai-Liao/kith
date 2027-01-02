//! The two wires.
//!
//! A client connection carries one CDP message (UTF-8 JSON) per frame: `[len u32 LE][payload]`. The next hop (a Unix
//! socket, then a relay to a WebSocket) maps one frame to one message. Chrome's debugging pipe is JSON with a NUL after
//! each message.

use std::io::{self, BufRead, Read, Write};

/// Largest message a client may announce; anything bigger is a broken or hostile stream. Chrome's own answers
/// (screenshots, response bodies) run to tens of megabytes.
pub const MAX_MESSAGE: usize = 256 << 20;

/// Reads one client frame; `Ok(None)` at a clean end of stream.
pub fn read(r: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut header = [0u8; 4];
    match r.read_exact(&mut header) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(header) as usize;
    if len > MAX_MESSAGE {
        return Err(io::Error::other(format!("browser frame of {len} bytes")));
    }
    // Grows with what arrives, so an announced length alone reserves nothing.
    let mut payload = Vec::new();
    r.take(len as u64).read_to_end(&mut payload)?;
    if payload.len() < len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(Some(payload))
}

pub fn write(w: &mut impl Write, payload: &[u8]) -> io::Result<()> {
    let len = u32::try_from(payload.len()).map_err(io::Error::other)?;
    w.write_all(&len.to_le_bytes())?;
    w.write_all(payload)?;
    w.flush()
}

/// Reads one message from Chrome's pipe; `None` once the pipe ends.
pub(crate) fn read_nul(r: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut message = Vec::new();
    r.read_until(0, &mut message)?;
    Ok((message.pop() == Some(0)).then_some(message))
}

pub(crate) fn write_nul(w: &mut impl Write, mut message: Vec<u8>) -> io::Result<()> {
    message.push(0);
    w.write_all(&message)?;
    w.flush()
}
