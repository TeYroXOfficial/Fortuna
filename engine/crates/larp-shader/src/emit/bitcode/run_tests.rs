//! A lane of a module run on the CPU, for tests: whole programs lowered from console code, and
//! [`Module::promote_i32`] against the variable it takes away.
use super::*;

/// What a lane did: the values each call it made without a result was given, and how it ended.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Ran {
    pub calls: Vec<(String, Vec<i64>)>,
    /// Blocks run; `None` when it did not end within the steps allowed.
    pub blocks: Option<usize>,
}

impl Module {
    /// The lane that `call` answers for (a called function's name and arguments), over at most
    /// `steps` blocks. Integers only; a float is its bits.
    pub(crate) fn run_lane(&self, steps: usize, call: &dyn Fn(&str, &[i64]) -> i64) -> Ran {
        let mut vals = vec![0i64; self.insts.len()];
        let mut memory: HashMap<V, i64> = HashMap::new();
        let mut ran = Ran { calls: Vec::new(), blocks: None };
        let (mut b, mut from) = (0, usize::MAX);
        let constant = |c: u32| match &self.consts[c as usize].1 {
            Const::Int(n) => *n,
            Const::Float(bits) => i64::from(*bits),
            Const::Undef | Const::Aggregate(_) => 0,
        };
        for step in 1..=steps {
            let get = |vals: &[i64], v: V| match v {
                V::Const(c) => constant(c),
                V::Inst(i) => vals[i as usize],
                V::Global(_) | V::Func(_) => 0,
            };
            let phis: Vec<(u32, i64)> = self.blocks[b]
                .phis
                .iter()
                .map(|&i| {
                    let Op::Phi(ways) = &self.insts[i as usize].op else { panic!("not a phi") };
                    let way = ways.iter().find(|w| w.1 == from).unwrap_or_else(|| panic!("no way {from} -> {b}"));
                    (i, get(&vals, way.0))
                })
                .collect();
            for (i, v) in phis {
                vals[i as usize] = v;
            }
            for &i in &self.blocks[b].body {
                let inst = &self.insts[i as usize];
                let bits = match self.types[inst.ty.0 as usize] {
                    TypeDef::Int(n) => n,
                    _ => 32,
                };
                let u = |v: V| get(&vals, v) as u32;
                let v = match &inst.op {
                    Op::Bin(op, x, y) => {
                        let (x, y) = (u(*x), u(*y));
                        i64::from(match op {
                            Bin::Add => x.wrapping_add(y),
                            Bin::Sub => x.wrapping_sub(y),
                            Bin::Mul => x.wrapping_mul(y),
                            Bin::Shl => x << (y & 31),
                            Bin::LShr => x >> (y & 31),
                            Bin::And => x & y,
                            Bin::Or => x | y,
                            Bin::Xor => x ^ y,
                            _ => 0,
                        })
                    }
                    Op::Cast(_, x) => get(&vals, *x),
                    Op::Cmp(p, x, y) => {
                        let (x, y) = (u(*x), u(*y));
                        i64::from(match *p {
                            pred::EQ => x == y,
                            pred::NE => x != y,
                            pred::IUGT => x > y,
                            pred::IUGE => x >= y,
                            pred::IULT => x < y,
                            pred::IULE => x <= y,
                            pred::SGT => x as i32 > y as i32,
                            pred::SGE => x as i32 >= y as i32,
                            pred::SLT => (x as i32) < y as i32,
                            pred::SLE => x as i32 <= y as i32,
                            _ => false,
                        })
                    }
                    Op::Select(c, x, y) => get(&vals, if get(&vals, *c) & 1 != 0 { *x } else { *y }),
                    Op::Load(p) => memory.get(p).copied().unwrap_or(0),
                    Op::Store(p, x) => {
                        memory.insert(*p, get(&vals, *x));
                        0
                    }
                    Op::Call(f, args) => {
                        let name = &self.funcs[*f as usize].name;
                        let args: Vec<i64> = args.iter().map(|&a| get(&vals, a)).collect();
                        if matches!(self.types[inst.ty.0 as usize], TypeDef::Void) {
                            ran.calls.push((name.clone(), args));
                            0
                        } else {
                            call(name, &args)
                        }
                    }
                    _ => 0,
                };
                vals[i as usize] = if bits == 1 { v & 1 } else { i64::from(v as u32) };
            }
            from = b;
            b = match self.blocks[b].term.expect("a terminator") {
                Term::Br(t) => t,
                Term::CondBr(c, t, f) => {
                    if get(&vals, c) & 1 != 0 {
                        t
                    } else {
                        f
                    }
                }
                Term::Ret => {
                    ran.blocks = Some(step);
                    return ran;
                }
            };
        }
        ran
    }
}

thread_local! {
    /// For tests on this thread: lanes to run over each program lowered ([`watch`]), by the
    /// number a lane has in its group, and what they did.
    pub(crate) static WATCHED: std::cell::RefCell<Option<(Vec<i64>, Vec<Ran>)>> = const { std::cell::RefCell::new(None) };
}

/// Runs the lanes of [`WATCHED`] over `m`, a program as lowered, before any clean-up.
pub(crate) fn watch(m: &Module) {
    WATCHED.with_borrow_mut(|w| {
        if let Some((lanes, ran)) = w {
            // threadIdInGroup, flattenedThreadIdInGroup; anything else (the group, a handle,
            // a constant) is 0
            *ran = lanes
                .iter()
                .map(|&lane| m.run_lane(100_000, &|_, args| if matches!(args.first(), Some(95 | 96)) { lane } else { 0 }))
                .collect();
        }
    });
}

/// Random programs of loads, stores and reports of one variable, over random branches (loops
/// inside one another, joins, blocks nothing reaches), do the same with the variable as with
/// plain values.
#[test]
fn promoted_variable_reads_what_was_stored() {
    let mut rng = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = |n: usize| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng >> 20) as usize % n
    };
    let (mut ended, mut phis) = (0, 0);
    for _ in 0..3_000 {
        let mut m = Module::default();
        let (void, i32t) = (m.void(), m.int(32));
        let main = m.func_ty(void, vec![]);
        m.ptr(main);
        m.function("main", main, None, true);
        let ask_ty = m.func_ty(i32t, vec![i32t]);
        let ask = m.function("ask", ask_ty, None, false);
        let say_ty = m.func_ty(void, vec![i32t, i32t]);
        let say = m.function("say", say_ty, None, false);
        let n = 2 + next(9);
        for _ in 0..n {
            m.new_block();
        }
        let slot = m.private_global("own", i32t);
        // (`run_lane` starts a variable at 0, as `promote_i32` does)
        for b in 0..n {
            let mut last = m.i32(b as u32);
            for _ in 0..next(5) {
                match next(4) {
                    0 => m.store(b, slot, last),
                    1 => last = m.load(b, slot),
                    2 => {
                        let one = m.i32(1);
                        last = m.bin(b, Bin::Add, last, one);
                    }
                    _ => {
                        let at = m.i32(b as u32);
                        m.call(b, say, vec![at, last]);
                    }
                }
            }
            let term = match next(5) {
                0 => Term::Ret,
                1 => Term::Br(1 + next(n - 1)),
                _ => {
                    let at = m.i32(b as u32);
                    let q = m.call(b, ask, vec![at]);
                    let zero = m.i32(0);
                    let c = m.cmp(b, pred::NE, q, zero);
                    Term::CondBr(c, 1 + next(n - 1), 1 + next(n - 1))
                }
            };
            m.terminate(b, term);
        }
        let answers: Vec<Vec<i64>> = (0..4).map(|_| (0..64).map(|_| next(2) as i64).collect()).collect();
        let run = |m: &Module, a: &[i64]| {
            let asked = std::cell::Cell::new(0);
            m.run_lane(60, &|_, _| {
                asked.set(asked.get() + 1);
                a[asked.get() % a.len()]
            })
        };
        let before: Vec<Ran> = answers.iter().map(|a| run(&m, a)).collect();
        m.promote_i32(slot, &[]);
        assert!(m.globals.is_empty());
        // Passes renumber the operands of every instruction made, in a block or not.
        for inst in &mut m.insts {
            super::map_operands(&mut inst.op, |v| assert!(*v != slot, "the variable is still named"));
        }
        for (b, blk) in m.blocks.iter().enumerate() {
            assert!(!blk.body.iter().any(|&i| matches!(m.insts[i as usize].op, Op::Load(_) | Op::Store(..))), "block {b}");
            phis += blk.phis.len();
        }
        let after: Vec<Ran> = answers.iter().map(|a| run(&m, a)).collect();
        ended += before.iter().filter(|r| r.blocks.is_some() && !r.calls.is_empty()).count();
        assert_eq!(before, after);
    }
    assert!(ended > 1_000 && phis > 1_000, "{ended} runs, {phis} phis");
}
