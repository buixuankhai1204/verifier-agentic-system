use tokio::io::{AsyncBufRead, AsyncBufReadExt};

use super::command;
use crate::platform::port::code_reader::CodeReaderError;

pub(super) struct Field {
    bytes: Vec<u8>,
    pub(super) cut: bool,
}

impl Field {
    pub(super) fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }
}

pub(super) async fn field(
    reader: &mut (impl AsyncBufRead + Unpin),
    delimiter: u8,
    limit: usize,
) -> Result<Option<Field>, CodeReaderError> {
    let mut field = Field {
        bytes: Vec::new(),
        cut: false,
    };
    loop {
        let buffered = reader.fill_buf().await.map_err(command::spawn_failure)?;
        if buffered.is_empty() {
            return Ok(None);
        }
        let end = buffered.iter().position(|byte| *byte == delimiter);
        let part = &buffered[..end.unwrap_or(buffered.len())];
        let room = limit - field.bytes.len();
        field.cut |= part.len() > room;
        field.bytes.extend_from_slice(&part[..part.len().min(room)]);
        let used = end.map_or(buffered.len(), |end| end + 1);
        reader.consume(used);
        if end.is_some() {
            return Ok(Some(field));
        }
    }
}
