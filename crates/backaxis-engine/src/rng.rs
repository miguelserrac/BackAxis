//! numpy's `default_rng`: SeedSequence, PCG64 (XSL-RR 128/64), bounded integers and shuffles.
//! The same seed gives the same Monte Carlo paths as `numpy.random.default_rng(seed)`.

const MULT: u128 = 0x2360_ED05_1FC6_5DA4_4385_DF64_9FCC_F645;
const INIT_A: u32 = 0x43b0_d7e5;
const MULT_A: u32 = 0x931e_8875;
const INIT_B: u32 = 0x8b51_f9dd;
const MULT_B: u32 = 0x58f3_8ded;
const MIX_L: u32 = 0xca01_f9dd;
const MIX_R: u32 = 0x4973_f715;
const SHIFT: u32 = 16;
const POOL: usize = 4;

/// `SeedSequence(seed).generate_state(4, np.uint64)`; `entropy` holds the seed as 32-bit
/// words, least significant first.
fn seed_state(entropy: &[u32]) -> [u64; 4] {
    let mut hash_const = INIT_A;
    let mut hash = |v: u32| -> u32 {
        let mut v = v ^ hash_const;
        hash_const = hash_const.wrapping_mul(MULT_A);
        v = v.wrapping_mul(hash_const);
        v ^ (v >> SHIFT)
    };
    let mix = |x: u32, y: u32| -> u32 {
        let r = MIX_L.wrapping_mul(x).wrapping_sub(MIX_R.wrapping_mul(y));
        r ^ (r >> SHIFT)
    };
    let mut pool = [0u32; POOL];
    for (i, p) in pool.iter_mut().enumerate() {
        *p = hash(entropy.get(i).copied().unwrap_or(0));
    }
    for src in 0..POOL {
        for dst in 0..POOL {
            if src != dst {
                pool[dst] = mix(pool[dst], hash(pool[src]));
            }
        }
    }
    for word in entropy.iter().skip(POOL) {
        for p in &mut pool {
            *p = mix(*p, hash(*word));
        }
    }
    let mut hash_const = INIT_B;
    let mut words = [0u32; 8];
    for (i, w) in words.iter_mut().enumerate() {
        let mut v = pool[i % POOL] ^ hash_const;
        hash_const = hash_const.wrapping_mul(MULT_B);
        v = v.wrapping_mul(hash_const);
        *w = v ^ (v >> SHIFT);
    }
    std::array::from_fn(|i| u64::from(words[2 * i]) | (u64::from(words[2 * i + 1]) << 32))
}

pub struct Rng {
    state: u128,
    inc: u128,
    /// High half of the last 64-bit output, not used yet.
    spare: Option<u32>,
}

impl Rng {
    pub fn new(seed: u128) -> Self {
        let mut words = Vec::new();
        let mut s = seed;
        while s > 0 {
            words.push(s as u32);
            s >>= 32;
        }
        let v = seed_state(&words);
        let wide = |hi: u64, lo: u64| (u128::from(hi) << 64) | u128::from(lo);
        let mut rng = Rng { state: 0, inc: (wide(v[2], v[3]) << 1) | 1, spare: None };
        rng.step();
        rng.state = rng.state.wrapping_add(wide(v[0], v[1]));
        rng.step();
        rng
    }

    pub fn state(&self) -> (u128, u128) {
        (self.state, self.inc)
    }

    fn step(&mut self) {
        self.state = self.state.wrapping_mul(MULT).wrapping_add(self.inc);
    }

    pub fn next_u64(&mut self) -> u64 {
        self.step();
        let xored = ((self.state >> 64) as u64) ^ (self.state as u64);
        xored.rotate_right((self.state >> 122) as u32)
    }

    fn next_u32(&mut self) -> u32 {
        if let Some(hi) = self.spare.take() {
            return hi;
        }
        let x = self.next_u64();
        self.spare = Some((x >> 32) as u32);
        x as u32
    }

    /// Uniform in `[0, 1)`.
    pub fn random(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0)
    }

    /// One draw of `integers(0, high)`.
    pub fn integer(&mut self, high: u64) -> u64 {
        let rng = high - 1;
        if rng == 0 {
            return 0;
        }
        if rng == u64::from(u32::MAX) {
            return u64::from(self.next_u32());
        }
        if rng < u64::from(u32::MAX) {
            let excl = rng as u32 + 1;
            let mut m = u64::from(self.next_u32()) * u64::from(excl);
            if (m as u32) < excl {
                let threshold = (u32::MAX - rng as u32) % excl;
                while (m as u32) < threshold {
                    m = u64::from(self.next_u32()) * u64::from(excl);
                }
            }
            return m >> 32;
        }
        if rng == u64::MAX {
            return self.next_u64();
        }
        let excl = rng + 1;
        let mut m = u128::from(self.next_u64()) * u128::from(excl);
        if (m as u64) < excl {
            let threshold = (u64::MAX - rng) % excl;
            while (m as u64) < threshold {
                m = u128::from(self.next_u64()) * u128::from(excl);
            }
        }
        (m >> 64) as u64
    }

    /// Uniform in `[0, max]` by masked rejection, as the shuffle uses it.
    fn interval(&mut self, max: u64) -> u64 {
        if max == 0 {
            return 0;
        }
        let mask = u64::MAX >> max.leading_zeros();
        loop {
            let v = if max <= u64::from(u32::MAX) { u64::from(self.next_u32()) } else { self.next_u64() } & mask;
            if v <= max {
                return v;
            }
        }
    }

    /// `permutation(values)`: a shuffled copy.
    pub fn permutation(&mut self, values: &[f64]) -> Vec<f64> {
        let mut out = values.to_vec();
        for i in (1..out.len()).rev() {
            out.swap(i, self.interval(i as u64) as usize);
        }
        out
    }
}
