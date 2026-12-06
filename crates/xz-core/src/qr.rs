/// A row-major QR symbol. Render it with a light border four modules wide.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QrMatrix {
    pub size: usize,
    pub modules: Vec<bool>,
}

// ISO/IEC 18004 Model 2, error correction level L, versions 1 through 8.
const DATA_WORDS: [usize; 8] = [19, 34, 55, 80, 108, 136, 156, 194];
const ECC_PER_BLOCK: [usize; 8] = [7, 10, 15, 20, 26, 18, 20, 24];
const BLOCKS: [usize; 8] = [1, 1, 1, 1, 1, 2, 2, 2];
const ALIGNMENT_CENTERS: [&[usize]; 8] = [
    &[],
    &[6, 18],
    &[6, 22],
    &[6, 26],
    &[6, 30],
    &[6, 34],
    &[6, 22, 38],
    &[6, 24, 42],
];

/// Encode text in byte mode. Non-ASCII text also carries the UTF-8 ECI designator.
pub fn encode_qr(text: &str) -> Option<QrMatrix> {
    let utf8_eci = !text.is_ascii();
    let overhead = if utf8_eci { 3 } else { 2 };
    let index = DATA_WORDS
        .iter()
        .position(|&capacity| text.len() <= capacity - overhead)?;
    let version = index + 1;
    let payload = data_codewords(text.as_bytes(), DATA_WORDS[index], utf8_eci);
    let codewords = interleave_blocks(&payload, BLOCKS[index], ECC_PER_BLOCK[index]);
    let pattern = function_patterns(version);
    let slots = data_slots(&pattern);
    debug_assert!(slots.len() >= codewords.len() * 8);

    let mut best = None;
    let mut best_score = usize::MAX;
    for mask in 0..8 {
        let mut board = pattern.clone();
        board.draw_format(mask);
        for (index, &(x, y)) in slots.iter().enumerate() {
            let dark = codewords
                .get(index / 8)
                .is_some_and(|word| word & (0x80 >> (index % 8)) != 0);
            board.put(x, y, dark ^ mask_applies(mask, x, y));
        }
        let matrix = QrMatrix {
            size: board.size,
            modules: board.modules.into_iter().map(Option::unwrap).collect(),
        };
        let score = penalty(&matrix);
        if score < best_score {
            best_score = score;
            best = Some(matrix);
        }
    }
    best
}

fn data_codewords(input: &[u8], capacity: usize, utf8_eci: bool) -> Vec<u8> {
    let mut bits = Vec::with_capacity(capacity * 8);
    let mut push = |word: u8, width: usize| {
        bits.extend((0..width).rev().map(|index| word & (1 << index) != 0));
    };
    if utf8_eci {
        push(0b0111, 4);
        push(26, 8);
    }
    push(0b0100, 4);
    push(input.len() as u8, 8);
    for &byte in input {
        push(byte, 8);
    }
    let terminated = (bits.len() + 4).min(capacity * 8);
    bits.resize(terminated.next_multiple_of(8), false);
    let mut bytes: Vec<_> = bits
        .as_chunks::<8>()
        .0
        .iter()
        .map(|byte| byte.iter().fold(0, |out, bit| out << 1 | u8::from(*bit)))
        .collect();
    bytes.extend(
        [0xec, 0x11]
            .into_iter()
            .cycle()
            .take(capacity - bytes.len()),
    );
    bytes
}

fn gf_multiply(mut left: u8, mut right: u8) -> u8 {
    let mut result = 0;
    while right != 0 {
        if right & 1 != 0 {
            result ^= left;
        }
        // Reduce by x^8 + x^4 + x^3 + x^2 + 1 when x^8 would overflow.
        let carry = left & 0x80 != 0;
        left = (left << 1) ^ if carry { 0x1d } else { 0 };
        right >>= 1;
    }
    result
}

fn rs_generator(degree: usize) -> Vec<u8> {
    let mut polynomial = vec![1];
    let mut root = 1;
    for _ in 0..degree {
        let mut product = vec![0; polynomial.len() + 1];
        for (index, coefficient) in polynomial.into_iter().enumerate() {
            product[index] ^= coefficient;
            product[index + 1] ^= gf_multiply(coefficient, root);
        }
        polynomial = product;
        root = gf_multiply(root, 2);
    }
    polynomial
}

fn rs_remainder(block: &[u8], generator: &[u8]) -> Vec<u8> {
    let mut remainder = block.to_vec();
    remainder.resize(block.len() + generator.len() - 1, 0);
    for start in 0..block.len() {
        let lead = remainder[start];
        for (value, &coefficient) in remainder[start..].iter_mut().zip(generator) {
            *value ^= gf_multiply(lead, coefficient);
        }
    }
    remainder.split_off(block.len())
}

fn interleave_blocks(data: &[u8], block_count: usize, ecc_count: usize) -> Vec<u8> {
    let block_size = data.len() / block_count;
    let blocks: Vec<_> = data.chunks_exact(block_size).collect();
    let generator = rs_generator(ecc_count);
    let corrections: Vec<_> = blocks
        .iter()
        .map(|block| rs_remainder(block, &generator))
        .collect();
    let mut interleaved = Vec::with_capacity(data.len() + ecc_count * block_count);
    for column in 0..block_size {
        interleaved.extend(blocks.iter().map(|block| block[column]));
    }
    for column in 0..ecc_count {
        interleaved.extend(corrections.iter().map(|block| block[column]));
    }
    interleaved
}

#[derive(Clone)]
struct Board {
    size: usize,
    modules: Vec<Option<bool>>,
}

impl Board {
    fn put(&mut self, x: usize, y: usize, dark: bool) {
        self.modules[y * self.size + x] = Some(dark);
    }

    fn draw_square_pattern(
        &mut self,
        x: usize,
        y: usize,
        radius: usize,
        dark: impl Fn(usize) -> bool,
    ) {
        for row in y.saturating_sub(radius)..=(y + radius).min(self.size - 1) {
            for col in x.saturating_sub(radius)..=(x + radius).min(self.size - 1) {
                self.put(col, row, dark(x.abs_diff(col).max(y.abs_diff(row))));
            }
        }
    }

    fn draw_format(&mut self, mask: usize) {
        let format = bch_code(0b01000 | mask, 10, 0x537) ^ 0x5412;
        let bit = |index| format & (1usize << index) != 0;
        for index in 0..6 {
            self.put(8, index, bit(index));
        }
        self.put(8, 7, bit(6));
        self.put(8, 8, bit(7));
        self.put(7, 8, bit(8));
        for index in 9..15 {
            self.put(14 - index, 8, bit(index));
        }
        for index in 0..8 {
            self.put(self.size - 1 - index, 8, bit(index));
        }
        for index in 8..15 {
            self.put(8, self.size - 15 + index, bit(index));
        }
        self.put(8, self.size - 8, true);
    }

    fn draw_version(&mut self, version: usize) {
        let encoded = bch_code(version, 12, 0x1f25);
        for index in 0..18 {
            let x = self.size - 11 + index % 3;
            let y = index / 3;
            let dark = encoded & (1 << index) != 0;
            self.put(x, y, dark);
            self.put(y, x, dark);
        }
    }
}

fn bch_code(data: usize, degree: usize, generator: usize) -> usize {
    let header = data << degree;
    let mut remainder = header;
    while remainder >= 1 << degree {
        let shift = remainder.ilog2() as usize - degree;
        remainder ^= generator << shift;
    }
    header | remainder
}

fn function_patterns(version: usize) -> Board {
    let size = 17 + 4 * version;
    let mut board = Board {
        size,
        modules: vec![None; size * size],
    };
    for coord in 8..size - 8 {
        board.put(coord, 6, coord % 2 == 0);
        board.put(6, coord, coord % 2 == 0);
    }
    for (x, y) in [(3, 3), (size - 4, 3), (3, size - 4)] {
        board.draw_square_pattern(x, y, 4, |distance| !matches!(distance, 2 | 4));
    }
    let centers = ALIGNMENT_CENTERS[version - 1];
    for &y in centers {
        for &x in centers {
            if ![(6, 6), (size - 7, 6), (6, size - 7)].contains(&(x, y)) {
                board.draw_square_pattern(x, y, 2, |distance| distance != 1);
            }
        }
    }
    board.draw_format(0);
    if version >= 7 {
        board.draw_version(version);
    }
    board
}

fn data_slots(board: &Board) -> Vec<(usize, usize)> {
    let mut slots = Vec::new();
    let mut right = board.size - 1;
    let mut upward = true;
    while right > 0 {
        if right == 6 {
            right -= 1;
        }
        for row in 0..board.size {
            let y = if upward { board.size - 1 - row } else { row };
            for x in [right, right - 1] {
                if board.modules[y * board.size + x].is_none() {
                    slots.push((x, y));
                }
            }
        }
        right = right.saturating_sub(2);
        upward = !upward;
    }
    slots
}

fn mask_applies(mask: usize, x: usize, y: usize) -> bool {
    let product = x * y;
    match mask {
        0 => (x + y).is_multiple_of(2),
        1 => y.is_multiple_of(2),
        2 => x.is_multiple_of(3),
        3 => (x + y).is_multiple_of(3),
        4 => (y / 2 + x / 3).is_multiple_of(2),
        5 => product % 2 + product % 3 == 0,
        6 => (product % 2 + product % 3).is_multiple_of(2),
        7 => ((x + y) % 2 + product % 3).is_multiple_of(2),
        _ => unreachable!("QR mask index"),
    }
}

fn penalty(matrix: &QrMatrix) -> usize {
    let size = matrix.size;
    let at = |x, y| matrix.modules[y * size + x];
    let mut score = 0;
    for position in 0..size {
        score += line_penalty((0..size).map(|x| at(x, position)));
        score += line_penalty((0..size).map(|y| at(position, y)));
    }
    for y in 1..size {
        for x in 1..size {
            let dark = at(x, y);
            if at(x - 1, y) == dark && at(x, y - 1) == dark && at(x - 1, y - 1) == dark {
                score += 3;
            }
        }
    }
    let dark = matrix.modules.iter().filter(|value| **value).count();
    let total = matrix.modules.len();
    score + (dark * 20).abs_diff(total * 10) / total * 10
}

fn line_penalty(line: impl Iterator<Item = bool>) -> usize {
    let mut runs = Vec::new();
    for dark in line {
        if let Some((color, count)) = runs.last_mut() {
            if *color == dark {
                *count += 1;
                continue;
            }
        }
        runs.push((dark, 1));
    }
    let mut score = 0;
    for (index, &(dark, width)) in runs.iter().enumerate() {
        if width >= 5 {
            score += width - 2;
        }
        if dark
            && runs.get(index + 1..index + 5).is_some_and(|following| {
                matches!(following, [(_, a), (_, b), (_, c), (_, d)] if *a == width && *b == 3 * width && *c == width && *d == width)
            })
            && (index > 0 && runs[index - 1].1 >= 4
                || runs.get(index + 5).is_some_and(|&(_, light)| light >= 4))
        {
            score += 40;
        }
    }
    score
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_correct_version_at_every_byte_capacity_boundary() {
        for (index, (previous, capacity)) in [0, 17, 32, 53, 78, 106, 134, 154, 192]
            .windows(2)
            .map(|pair| (pair[0], pair[1]))
            .enumerate()
        {
            for length in [previous + 1, capacity] {
                let qr = encode_qr(&"x".repeat(length)).unwrap();
                assert_eq!(qr.size, 21 + 4 * index, "{length}");
                assert_eq!(qr.modules.len(), qr.size * qr.size);
            }
        }
        assert!(encode_qr("").is_some());
        assert!(encode_qr(&"x".repeat(193)).is_none());
        assert_eq!(encode_qr(&"岛".repeat(11)).unwrap().size, 29);
    }

    #[test]
    fn finder_patterns_and_pairing_payload_are_deterministic() {
        let prefix = "http://192.168.100.204:37921/v1/sms?token=";
        let payload = format!("{prefix}{}", "a".repeat(150 - prefix.len()));
        let qr = encode_qr(&payload).unwrap();
        assert_eq!(qr, encode_qr(&payload).unwrap());
        assert_eq!(qr.size, 45);
        let expected = [
            "1111111", "1000001", "1011101", "1011101", "1011101", "1000001", "1111111",
        ];
        for (x, y) in [(0, 0), (qr.size - 7, 0), (0, qr.size - 7)] {
            for (row, bits) in expected.iter().enumerate() {
                for (col, bit) in bits.bytes().enumerate() {
                    assert_eq!(qr.modules[(y + row) * qr.size + x + col], bit == b'1');
                }
            }
        }
        assert!(qr.modules[(qr.size - 8) * qr.size + 8]);
    }
}
