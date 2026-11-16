//! SSE record framing shared by the app-side commit policy and this crate's usage
//! fallback walker.

pub fn find_sse_record_boundary(buffer: &[u8]) -> Option<(usize, usize)> {
    let mut cursor = 0;
    while cursor < buffer.len() {
        let (line_end, line_ending_len) = next_sse_line_ending(buffer, cursor)?;
        let next_line_start = line_end + line_ending_len;
        let (next_line_end, next_line_ending_len) = next_sse_line_ending(buffer, next_line_start)?;
        if next_line_end == next_line_start {
            return Some((
                line_end,
                line_ending_len.saturating_add(next_line_ending_len),
            ));
        }
        cursor = next_line_start;
    }
    None
}

fn next_sse_line_ending(buffer: &[u8], start: usize) -> Option<(usize, usize)> {
    let relative = buffer
        .get(start..)?
        .iter()
        .position(|byte| matches!(byte, b'\r' | b'\n'))?;
    let index = start + relative;
    let ending_len = if buffer[index] == b'\r' && buffer.get(index + 1) == Some(&b'\n') {
        2
    } else {
        1
    };
    Some((index, ending_len))
}
