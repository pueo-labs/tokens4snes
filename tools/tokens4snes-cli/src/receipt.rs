//! Size-bounded inputs shared by the offline cartridge receipt commands.
use std::{fs::File, io::Read};

pub(crate) fn read(path: &str, len: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(len as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("{path}: {e}"))?;
    if bytes.len() != len {
        return Err(format!("{path}: expected exactly {len} bytes"));
    }
    Ok(bytes)
}
