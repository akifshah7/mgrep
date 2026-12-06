//! Line buffering and binary sniffing. Contents stay bytes throughout.

use std::io::{self, BufRead, Cursor, Read};

/// Bytes sniffed to decide whether a file is binary (NUL is the only signal).
pub(crate) const SNIFF_LEN: usize = 8192;

/// Split one line, borrowing the buffer that owns it.
#[derive(Debug)]
pub(crate) struct Line<'a> {
    /// 1-based, counted across every line including unselected ones.
    pub(crate) number: u64,
    /// Original bytes, terminator included.
    pub(crate) raw: &'a [u8],
    /// Bytes matched against: `raw` without trailing `\n`, then one trailing `\r`.
    pub(crate) text: &'a [u8],
}

/// Reuses one allocation across lines.
pub(crate) struct LineBuffer {
    buf: Vec<u8>,
    number: u64,
}

impl LineBuffer {
    pub(crate) fn new() -> Self {
        Self {
            buf: Vec::new(),
            number: 0,
        }
    }

    pub(crate) fn read_line<'a, R: BufRead + ?Sized>(
        &'a mut self,
        reader: &mut R,
    ) -> io::Result<Option<Line<'a>>> {
        self.buf.clear();
        let read = reader.read_until(b'\n', &mut self.buf)?;
        if read == 0 {
            return Ok(None);
        }
        self.number = self
            .number
            .checked_add(1)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "line number overflow"))?;
        let mut text = self.buf.as_slice();
        if let Some((&b'\n', rest)) = text.split_last() {
            text = rest;
            if let Some((&b'\r', rest)) = text.split_last() {
                text = rest;
            }
        }
        Ok(Some(Line {
            number: self.number,
            raw: &self.buf,
            text,
        }))
    }
}

/// What sniffing produced: a binary flag and a reader that still yields every byte.
pub(crate) type Sniffed<R> = io::Chain<Cursor<Vec<u8>>, R>;

/// Read at most [`SNIFF_LEN`] bytes, then chain them back in front of `reader`.
/// Short reads are fine; no byte is consumed without being returned later.
pub(crate) fn sniff<R: Read>(mut reader: R) -> io::Result<(bool, Sniffed<R>)> {
    let mut prefix = Vec::new();
    reader
        .by_ref()
        .take(SNIFF_LEN as u64)
        .read_to_end(&mut prefix)?;
    let binary = prefix.contains(&0);
    Ok((binary, Cursor::new(prefix).chain(reader)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufReader;

    fn lines(input: &[u8]) -> Vec<(u64, Vec<u8>, Vec<u8>)> {
        let mut reader = BufReader::new(input);
        let mut buffer = LineBuffer::new();
        let mut out = Vec::new();
        while let Some(line) = buffer.read_line(&mut reader).unwrap() {
            out.push((line.number, line.raw.to_vec(), line.text.to_vec()));
        }
        out
    }

    #[test]
    fn lf_crlf_and_lone_cr() {
        let got = lines(b"a\nb\r\nc\rd\n");
        assert_eq!(got[0], (1, b"a\n".to_vec(), b"a".to_vec()));
        assert_eq!(got[1], (2, b"b\r\n".to_vec(), b"b".to_vec()));
        assert_eq!(got[2], (3, b"c\rd\n".to_vec(), b"c\rd".to_vec()));
    }

    #[test]
    fn strips_only_one_trailing_cr() {
        let got = lines(b"a\r\r\n");
        assert_eq!(got[0].2, b"a\r");
        assert_eq!(got[0].1, b"a\r\r\n");
    }

    #[test]
    fn missing_final_newline_is_a_line() {
        let got = lines(b"a\nb");
        assert_eq!(got.len(), 2);
        assert_eq!(got[1], (2, b"b".to_vec(), b"b".to_vec()));
    }

    #[test]
    fn empty_input_has_no_lines() {
        assert!(lines(b"").is_empty());
    }

    #[test]
    fn invalid_utf8_is_preserved() {
        let got = lines(&[b'b', b'a', b'd', b':', 0xff, 0xfe, b'\n']);
        assert_eq!(got[0].1, [b'b', b'a', b'd', b':', 0xff, 0xfe, b'\n']);
        assert_eq!(got[0].2, [b'b', b'a', b'd', b':', 0xff, 0xfe]);
    }

    #[test]
    fn very_long_line() {
        let mut input = vec![b'x'; 200_000];
        input.push(b'\n');
        let got = lines(&input);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].2.len(), 200_000);
    }

    #[test]
    fn nul_at_sniff_boundary() {
        let mut inside = vec![b'a'; SNIFF_LEN];
        inside[SNIFF_LEN - 1] = 0;
        let (binary, _) = sniff(Cursor::new(inside)).unwrap();
        assert!(binary);
        let mut outside = vec![b'a'; SNIFF_LEN];
        outside.push(0);
        let (binary, _) = sniff(Cursor::new(outside)).unwrap();
        assert!(!binary);
    }

    struct ShortReader<'a> {
        data: &'a [u8],
        pos: usize,
    }
    impl Read for ShortReader<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = (self.data.len() - self.pos).min(buf.len()).min(3);
            buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }
    }

    #[test]
    fn sniff_chains_short_reads_without_losing_bytes() {
        let mut data = vec![b'a'; SNIFF_LEN + 100];
        data[10] = 0;
        let (binary, mut chained) = sniff(ShortReader { data: &data, pos: 0 }).unwrap();
        assert!(binary);
        let mut all = Vec::new();
        chained.read_to_end(&mut all).unwrap();
        assert_eq!(all, data);
    }

    #[test]
    fn empty_sniff_is_text() {
        let (binary, mut chained) = sniff(Cursor::new(Vec::new())).unwrap();
        assert!(!binary);
        let mut all = Vec::new();
        chained.read_to_end(&mut all).unwrap();
        assert!(all.is_empty());
    }
}
