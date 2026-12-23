//! A streaming gzip reader for rotated pacman logs (RFC 1951 and 1952).
//!
//! It holds one window and one input buffer, whatever the archive claims to
//! hold, and checks the trailer before it reports the end.

use std::io::{self, Read};

const WINDOW: usize = 32 * 1024;
const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DISTANCE_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DISTANCE_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CODE_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_owned())
}

/// A canonical Huffman code: how many codes have each length, then the symbols.
struct Code {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Code {
    /// `partial_allowed` admits the one-code distance table that RFC 1951 permits.
    fn new(lengths: &[u8], partial_allowed: bool) -> io::Result<Self> {
        let mut counts = [0_u16; 16];
        for length in lengths {
            counts[*length as usize] += 1;
        }
        counts[0] = 0;
        let mut left: i32 = 1;
        let mut used: u32 = 0;
        for count in counts.iter().skip(1) {
            left = left * 2 - i32::from(*count);
            used += u32::from(*count);
            if left < 0 {
                return Err(invalid("oversubscribed deflate code"));
            }
        }
        if left > 0 && !(partial_allowed && used <= 1) {
            return Err(invalid("incomplete deflate code"));
        }
        let mut offsets = [0_u16; 16];
        for length in 1..15 {
            offsets[length + 1] = offsets[length] + counts[length];
        }
        let mut symbols = vec![0_u16; used as usize];
        for (symbol, length) in lengths.iter().enumerate() {
            if *length != 0 {
                let offset = &mut offsets[*length as usize];
                symbols[*offset as usize] = symbol as u16;
                *offset += 1;
            }
        }
        Ok(Self { counts, symbols })
    }
}

enum State {
    Header,
    BlockStart,
    Stored(usize),
    Coded(Code, Code),
    Copy(usize, usize, Code, Code),
    Trailer,
    Done,
}

pub struct GzipReader<R: Read> {
    source: R,
    input: Vec<u8>,
    input_at: usize,
    input_end: usize,
    bits: u32,
    bit_count: u32,
    window: Vec<u8>,
    window_at: usize,
    produced: u64,
    checksum: u32,
    table: Vec<u32>,
    last_block: bool,
    state: State,
}

impl<R: Read> GzipReader<R> {
    pub fn new(source: R) -> Self {
        let mut table = Vec::new();
        for index in 0..256_u32 {
            let mut value = index;
            for _ in 0..8 {
                value = if value & 1 == 1 {
                    (value >> 1) ^ 0xedb8_8320
                } else {
                    value >> 1
                };
            }
            table.push(value);
        }
        Self {
            source,
            input: vec![0; 16 * 1024],
            input_at: 0,
            input_end: 0,
            bits: 0,
            bit_count: 0,
            window: vec![0; WINDOW],
            window_at: 0,
            produced: 0,
            checksum: 0xffff_ffff,
            table,
            last_block: false,
            state: State::Header,
        }
    }

    fn byte(&mut self) -> io::Result<u8> {
        while self.input_at == self.input_end {
            match self.source.read(&mut self.input) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "truncated gzip stream".to_owned(),
                    ))
                }
                Ok(count) => {
                    self.input_at = 0;
                    self.input_end = count;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        let byte = self.input[self.input_at];
        self.input_at += 1;
        Ok(byte)
    }

    fn take_bits(&mut self, count: u32) -> io::Result<u32> {
        while self.bit_count < count {
            let byte = self.byte()?;
            self.bits |= u32::from(byte) << self.bit_count;
            self.bit_count += 8;
        }
        let value = self.bits & ((1_u32 << count) - 1);
        self.bits >>= count;
        self.bit_count -= count;
        Ok(value)
    }

    fn little_endian(&mut self, count: u32) -> io::Result<u32> {
        let mut value = 0;
        for index in 0..count {
            value |= u32::from(self.byte()?) << (8 * index);
        }
        Ok(value)
    }

    fn symbol(&mut self, code: &Code) -> io::Result<usize> {
        let mut value: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for length in 1..16 {
            value |= self.take_bits(1)? as i32;
            let count = i32::from(code.counts[length]);
            if value - count < first {
                let place = (index + (value - first)) as usize;
                return Ok(usize::from(code.symbols[place]));
            }
            index += count;
            first = (first + count) << 1;
            value <<= 1;
        }
        Err(invalid("invalid deflate code"))
    }

    fn emit(&mut self, byte: u8) {
        self.window[self.window_at] = byte;
        self.window_at = (self.window_at + 1) % WINDOW;
        self.produced += 1;
        let index = (self.checksum ^ u32::from(byte)) & 0xff;
        self.checksum = self.table[index as usize] ^ (self.checksum >> 8);
    }

    fn header(&mut self) -> io::Result<()> {
        let mut fixed = [0_u8; 10];
        for slot in fixed.iter_mut() {
            *slot = self.byte()?;
        }
        if fixed[0] != 0x1f || fixed[1] != 0x8b || fixed[2] != 8 || fixed[3] & 0xe0 != 0 {
            return Err(invalid("invalid gzip header"));
        }
        let flags = fixed[3];
        if flags & 4 != 0 {
            let length = self.little_endian(2)?;
            for _ in 0..length {
                self.byte()?;
            }
        }
        for flag in [8, 16] {
            if flags & flag != 0 {
                while self.byte()? != 0 {}
            }
        }
        if flags & 2 != 0 {
            self.little_endian(2)?;
        }
        Ok(())
    }

    fn block(&mut self) -> io::Result<State> {
        if self.last_block {
            self.bits = 0;
            self.bit_count = 0;
            return Ok(State::Trailer);
        }
        self.last_block = self.take_bits(1)? == 1;
        match self.take_bits(2)? {
            0 => {
                self.bits = 0;
                self.bit_count = 0;
                let length = self.little_endian(2)?;
                if self.little_endian(2)? != length ^ 0xffff {
                    return Err(invalid("invalid stored block length"));
                }
                Ok(State::Stored(length as usize))
            }
            1 => {
                let mut lengths = vec![8_u8; 288];
                for length in lengths.iter_mut().take(256).skip(144) {
                    *length = 9;
                }
                for length in lengths.iter_mut().take(280).skip(256) {
                    *length = 7;
                }
                Ok(State::Coded(
                    Code::new(&lengths, false)?,
                    Code::new(&[5; 32], false)?,
                ))
            }
            2 => self.dynamic(),
            _ => Err(invalid("invalid deflate block type")),
        }
    }

    fn dynamic(&mut self) -> io::Result<State> {
        let literals = self.take_bits(5)? as usize + 257;
        let distances = self.take_bits(5)? as usize + 1;
        let codes = self.take_bits(4)? as usize + 4;
        if literals > 286 || distances > 30 {
            return Err(invalid("too many deflate codes"));
        }
        let mut lengths = vec![0_u8; 19];
        for place in CODE_ORDER.iter().take(codes) {
            lengths[*place] = self.take_bits(3)? as u8;
        }
        let code = Code::new(&lengths, false)?;
        let mut lengths: Vec<u8> = Vec::new();
        while lengths.len() < literals + distances {
            let symbol = self.symbol(&code)?;
            let (value, repeat) = match symbol {
                16 => {
                    let Some(previous) = lengths.last().copied() else {
                        return Err(invalid("deflate length repeats nothing"));
                    };
                    (previous, 3 + self.take_bits(2)?)
                }
                17 => (0, 3 + self.take_bits(3)?),
                18 => (0, 11 + self.take_bits(7)?),
                _ => (symbol as u8, 1),
            };
            for _ in 0..repeat {
                lengths.push(value);
            }
        }
        if lengths.len() > literals + distances {
            return Err(invalid("too many deflate lengths"));
        }
        if lengths[256] == 0 {
            return Err(invalid("deflate block has no end"));
        }
        let distance_lengths = lengths.split_off(literals);
        Ok(State::Coded(
            Code::new(&lengths, true)?,
            Code::new(&distance_lengths, true)?,
        ))
    }

    fn trailer(&mut self) -> io::Result<()> {
        if self.little_endian(4)? != !self.checksum {
            return Err(invalid("gzip checksum mismatch"));
        }
        if self.little_endian(4)? != self.produced as u32 {
            return Err(invalid("gzip length mismatch"));
        }
        Ok(())
    }

    fn fill(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut written = 0;
        while written < buffer.len() {
            // An error leaves `Done`, so a caller that reads on gets no garbage.
            match std::mem::replace(&mut self.state, State::Done) {
                State::Header => {
                    self.header()?;
                    self.state = State::BlockStart;
                }
                State::BlockStart => self.state = self.block()?,
                State::Stored(0) => self.state = State::BlockStart,
                State::Stored(left) => {
                    let byte = self.byte()?;
                    self.emit(byte);
                    buffer[written] = byte;
                    written += 1;
                    self.state = State::Stored(left - 1);
                }
                State::Copy(0, _, literals, distances) => {
                    self.state = State::Coded(literals, distances);
                }
                State::Copy(left, distance, literals, distances) => {
                    let byte = self.window[(self.window_at + WINDOW - distance) % WINDOW];
                    self.emit(byte);
                    buffer[written] = byte;
                    written += 1;
                    self.state = State::Copy(left - 1, distance, literals, distances);
                }
                State::Coded(literals, distances) => {
                    let symbol = self.symbol(&literals)?;
                    if symbol < 256 {
                        self.emit(symbol as u8);
                        buffer[written] = symbol as u8;
                        written += 1;
                        self.state = State::Coded(literals, distances);
                    } else if symbol == 256 {
                        self.state = State::BlockStart;
                    } else {
                        let place = symbol - 257;
                        if place >= LENGTH_BASE.len() {
                            return Err(invalid("invalid deflate length"));
                        }
                        let extra = self.take_bits(u32::from(LENGTH_EXTRA[place]))?;
                        let length = usize::from(LENGTH_BASE[place]) + extra as usize;
                        let place = self.symbol(&distances)?;
                        if place >= DISTANCE_BASE.len() {
                            return Err(invalid("invalid deflate distance"));
                        }
                        let extra = self.take_bits(u32::from(DISTANCE_EXTRA[place]))?;
                        let distance = usize::from(DISTANCE_BASE[place]) + extra as usize;
                        if distance as u64 > self.produced {
                            return Err(invalid("deflate distance is too far back"));
                        }
                        self.state = State::Copy(length, distance, literals, distances);
                    }
                }
                State::Trailer => self.trailer()?,
                State::Done => break,
            }
        }
        Ok(written)
    }
}

impl<R: Read> Read for GzipReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.fill(buffer)
    }
}
