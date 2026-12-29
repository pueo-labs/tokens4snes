//! Enough of a 65816 to run the matrix bench and the kernel benches.
//!
//! Native mode, the width flags, a LoROM window, the low WRAM mirror, and the
//! PPU multiply latch. Unimplemented opcodes fail the run. This is the T0
//! stand-in from issue #17 for kernel rows only. It is not a console.

use crate::mac::Latch;
#[path = "cache_traffic.rs"]
mod cache_traffic;
pub(crate) use cache_traffic::{CacheReplay, CacheTraffic};

const FLAG_C: u8 = 0x01;
const FLAG_Z: u8 = 0x02;
const FLAG_I: u8 = 0x04;
const FLAG_D: u8 = 0x08;
const FLAG_X: u8 = 0x10;
const FLAG_M: u8 = 0x20;
const FLAG_V: u8 = 0x40;
const FLAG_N: u8 = 0x80;

const STEP_CAP: u64 = 2_000_000;

#[derive(Default)]
struct CpuMath {
    wrmpya: u8,
    wrdiv: u16,
    rddiv: u16,
    rdmpy: u16,
    ready_at_clock: u64,
}

pub struct Cpu {
    rom: Vec<u8>,
    pub wram: Vec<u8>,
    pub sram: Vec<u8>,
    a: u16,
    x: u16,
    y: u16,
    sp: u16,
    d: u16,
    pc: u16,
    pbr: u8,
    dbr: u8,
    p: u8,
    e: bool,
    latch: Latch,
    math: CpuMath,
    pub clocks: u64,
    pub(crate) cache_traffic: Option<CacheTraffic>,
    memsel: bool,
    pub steps: u64,
    trace: bool,
    trace_op: u8,
    trace_op_bank: u8,
    trace_op_pc: u16,
    /// ROM data reads. Instruction fetches are not included. Empty unless
    /// `run_traced` was used. Recording does not change `clocks`.
    pub(crate) rom_reads: Vec<RomDataRead>,
    /// Writes of `$420D`. Empty unless `run_traced` was used.
    pub(crate) memsel_writes: Vec<MemselWrite>,
}

/// One data read from ROM, with the opcode that issued it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RomDataRead {
    pub memsel: bool,
    pub op: u8,
    pub op_bank: u8,
    pub op_addr: u16,
    pub bank: u8,
    pub addr: u16,
}

/// One write of `MEMSEL` at `$420D`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MemselWrite {
    pub op: u8,
    pub op_bank: u8,
    pub op_addr: u16,
    pub value: u8,
}

fn system_bank(bank: u8) -> bool {
    bank <= 0x3F || (0x80..=0xBF).contains(&bank)
}

enum Region {
    Wram(usize),
    Sram(usize),
    Rom(usize),
    Ppu(u16),
    CpuReg(u16),
}

pub struct RunOptions {
    /// When set, the fast path in the ROM sees a nonzero mailbox at `$000E`.
    pub fast: bool,
    /// Fire one NMI after this many instructions.
    pub nmi_at: Option<u64>,
    /// NMI handler mailbox `$000F`. Nonzero writes `$211B`.
    pub bad_nmi: bool,
}

impl Cpu {
    pub fn run(rom: &[u8], opts: &RunOptions) -> Result<Cpu, String> {
        Self::run_inner(rom, opts, false, 0, None)
    }

    /// Same run as `run`, and it also records ROM data reads and `$420D` writes.
    /// Instruction fetches are not recorded. `clocks` matches `run`.
    pub(crate) fn run_traced(rom: &[u8], opts: &RunOptions) -> Result<Cpu, String> {
        Self::run_inner(rom, opts, true, 0, None)
    }

    pub(crate) fn first_position_traced(rom: &[u8], opts: &RunOptions) -> Result<Cpu, String> {
        Self::run_inner(rom, opts, true, 5, None)
    }

    pub(crate) fn first_position(rom: &[u8], opts: &RunOptions) -> Result<Cpu, String> {
        Self::run_inner(rom, opts, false, 5, None)
    }

    pub(crate) fn sequence(rom: &[u8], opts: &RunOptions, positions: u16) -> Result<Cpu, String> {
        Self::run_inner(rom, opts, false, positions.checked_mul(6).ok_or("sequence too long")?, None)
    }

    pub(crate) fn cache_replay(rom: &[u8], seed: &CacheReplay<'_>) -> Result<Cpu, String> {
        let stages = if seed.position == 0 { 12 } else { 6 };
        Self::run_inner(rom, &RunOptions { fast: false, nmi_at: None, bad_nmi: false }, false, stages, Some(seed))
    }

    fn run_inner(rom: &[u8], opts: &RunOptions, trace: bool, stages: u16, seed: Option<&CacheReplay<'_>>) -> Result<Cpu, String> {
        if !matches!(rom.len(), 32768 | 131072 | 524288 | 2097152) {
            return Err(format!("bench ROM is {} bytes, expected 32768, 131072, 524288 or 2097152", rom.len()));
        }
        let mut cpu = Cpu {
            rom: rom.to_vec(),
            wram: vec![0; 128 * 1024],
            sram: vec![0xFF; 8192],
            a: 0,
            x: 0,
            y: 0,
            sp: 0x01FF,
            d: 0,
            pc: 0,
            pbr: 0,
            dbr: 0,
            p: FLAG_I | FLAG_X | FLAG_M,
            e: true,
            latch: Latch::new(),
            math: CpuMath::default(),
            clocks: 0,
            memsel: false,
            steps: 0,
            trace,
            cache_traffic: seed.map(|_| CacheTraffic::default()),
            trace_op: 0,
            trace_op_bank: 0,
            trace_op_pc: 0,
            rom_reads: Vec::new(),
            memsel_writes: Vec::new(),
        };
        if opts.fast {
            cpu.wram[0x000E] = 1;
        }
        if opts.bad_nmi {
            cpu.wram[0x000F] = 1;
        }
        let reset = u16::from_le_bytes([cpu.rom[0x7FFC], cpu.rom[0x7FFD]]);
        cpu.pc = reset;
        let mut pending_seed = seed;
        let has_history = u16::from(seed.is_some_and(|s| s.position != 0));
        let mut stage = 0;
        let mut stage_start = 0;
        let mut heads_done = 0u16;
        let mut nmi_fired = false;
        loop {
            cpu.step()?;
            cpu.steps += 1;
            // FastROM reset has initialized the stack, flags, stage and prefix.
            // Restore only earlier records and the logical sequence cursor at
            // its first far transfer, before the first layer fetches its token.
            if cpu.pbr == 0x80 && let Some(seed) = pending_seed.take() {
                if !cpu.memsel || cpu.pc < 0x8000 {
                    return Err("cache replay missed the FastROM entry".into());
                }
                seed.restore(&mut cpu.wram)?;
                if let Some(traffic) = cpu.cache_traffic.as_mut() { traffic.entry_clocks = cpu.clocks; }
            }
            if stages > 5 {
                let heads = u16::from_le_bytes([cpu.wram[0x1f4a], cpu.wram[0x1f4b]]);
                if heads != heads_done {
                    let position = stage / 6 + has_history;
                    let layer = stage % 6;
                    if position == 0 || layer >= 5 || heads != heads_done + 1
                        || heads > ((position-1)*5 + layer + 1)*8 {
                        return Err("unexpected attention-head transition".into());
                    }
                    heads_done = heads;
                    stage_start = cpu.steps;
                }
            }
            let completed = u16::from_le_bytes([cpu.wram[4], cpu.wram[5]]);
            if stages != 0 && completed != stage {
                if completed != stage + 1 || stage == stages {
                    return Err("invalid first-position layer transition".into());
                }
                stage = completed;
                stage_start = cpu.steps;
                if let Some(traffic) = cpu.cache_traffic.as_mut() { traffic.stage_ends.push(cpu.clocks); }
            }
            if cpu.wram[0x0010] == 1 {
                if stages != 0 && stage != stages {
                    return Err("first-position ROM stopped before its last layer".into());
                }
                if stages > 5 && heads_done != (stages / 6 + has_history - 1)*40 {
                    return Err("incomplete attention-head sequence".into());
                }
                break;
            }
            if cpu.steps - stage_start > STEP_CAP {
                return Err(format!("bench ROM exceeded the step cap in stage {stage} at ${:02X}:{:04X}", cpu.pbr, cpu.pc));
            }
            if !nmi_fired && opts.nmi_at == Some(cpu.steps) {
                cpu.nmi()?;
                nmi_fired = true;
            }
        }
        if pending_seed.is_some() { return Err("cache replay never entered FastROM".into()); }
        Ok(cpu)
    }

    fn m8(&self) -> bool {
        self.p & FLAG_M != 0
    }

    fn x8(&self) -> bool {
        self.p & FLAG_X != 0
    }

    fn flag(&self, bit: u8) -> bool {
        self.p & bit != 0
    }

    fn set_flag(&mut self, bit: u8, on: bool) {
        if on {
            self.p |= bit;
        } else {
            self.p &= !bit;
        }
    }

    /// Write P. Setting the index flag drops the hidden high byte of X and Y.
    /// A later 16-bit index does not bring that byte back.
    fn write_p(&mut self, p: u8) {
        self.p = p;
        if self.x8() {
            self.x &= 0x00FF;
            self.y &= 0x00FF;
        }
    }

    fn set_nz_width(&mut self, value: u16, eight: bool) {
        let zero = if eight { value as u8 == 0 } else { value == 0 };
        let neg = if eight {
            value & 0x80 != 0
        } else {
            value & 0x8000 != 0
        };
        self.set_flag(FLAG_Z, zero);
        self.set_flag(FLAG_N, neg);
    }

    fn region(&self, bank: u8, addr: u16) -> Result<Region, String> {
        let lorom = system_bank(bank);
        if lorom && addr <= 0x1FFF {
            return Ok(Region::Wram(addr as usize));
        }
        if bank == 0x7E {
            return Ok(Region::Wram(addr as usize));
        }
        if bank == 0x7F {
            return Ok(Region::Wram(0x1_0000 + addr as usize));
        }
        if (0x70..=0x7D).contains(&bank) && addr < 0x8000 {
            return Ok(Region::Sram((addr as usize) & (self.sram.len() - 1)));
        }
        if lorom && (0x2100..=0x21FF).contains(&addr) {
            return Ok(Region::Ppu(addr));
        }
        if lorom && (0x4200..=0x421F).contains(&addr) {
            return Ok(Region::CpuReg(addr));
        }
        if lorom && addr >= 0x8000 {
            let offset = usize::from(bank & 0x7F)*32768 + usize::from(addr-0x8000);
            if offset < self.rom.len() { return Ok(Region::Rom(offset)); }
        }
        Err(format!("unmapped ${bank:02X}:{addr:04X}"))
    }

    fn charge(&mut self, bank: u8, addr: u16) {
        // The register file exists only in the system banks. $7E:2100 is
        // Work RAM, and so is $7E:4200.
        let io = system_bank(bank)
            && ((0x2100..=0x21FF).contains(&addr) || (0x4200..=0x421F).contains(&addr));
        let fast_rom = self.memsel && bank >= 0x80 && addr >= 0x8000;
        // I/O and FastROM are 6 master clocks. WRAM and SlowROM are 8.
        self.clocks += if io || fast_rom { 6 } else { 8 };
    }

    fn read(&mut self, bank: u8, addr: u16) -> Result<u8, String> {
        self.read_bus(bank, addr, true)
    }

    fn read_indexed_address(&mut self, address: u32, byte: bool) -> Result<u16, String> {
        // Splitting the address at each read wraps the bus at 24 bits.
        let lo = self.read((address >> 16) as u8, address as u16)?;
        if byte {
            return Ok(u16::from(lo));
        }
        let next = address + 1;
        let hi = self.read((next >> 16) as u8, next as u16)?;
        Ok(u16::from_le_bytes([lo, hi]))
    }

    fn read_bus(&mut self, bank: u8, addr: u16, data: bool) -> Result<u8, String> {
        self.charge(bank, addr);
        match self.region(bank, addr)? {
            Region::Wram(i) => {
                let value = self.wram[i];
                if let Some(traffic) = self.cache_traffic.as_mut()
                    && data && matches!(i, 0x4000..0xc800 | 0x10000..0x1cc00)
                {
                    traffic.record(bank, addr, value);
                }
                Ok(value)
            }
            Region::Sram(i) => Ok(self.sram[i]),
            Region::Rom(i) => {
                if self.trace && data {
                    self.rom_reads.push(RomDataRead {
                        memsel: self.memsel,
                        op: self.trace_op,
                        op_bank: self.trace_op_bank,
                        op_addr: self.trace_op_pc,
                        bank,
                        addr,
                    });
                }
                Ok(self.rom[i])
            }
            Region::Ppu(a) => Ok(self.latch.read_product_byte(a).unwrap_or(0)),
            Region::CpuReg(a @ 0x4214..=0x4217) => {
                if self.clocks < self.math.ready_at_clock {
                    return Err(format!(
                        "5A22 math register ${a:04X} read at clock {} before ready_at {}",
                        self.clocks, self.math.ready_at_clock
                    ));
                }
                Ok(match a {
                    0x4214 => self.math.rddiv as u8,
                    0x4215 => (self.math.rddiv >> 8) as u8,
                    0x4216 => self.math.rdmpy as u8,
                    0x4217 => (self.math.rdmpy >> 8) as u8,
                    _ => unreachable!(),
                })
            }
            Region::CpuReg(_) => Ok(0),
        }
    }

    fn write(&mut self, bank: u8, addr: u16, value: u8) -> Result<(), String> {
        self.charge(bank, addr);
        match self.region(bank, addr)? {
            Region::Wram(i) => self.wram[i] = value,
            Region::Sram(i) => self.sram[i] = value,
            Region::Rom(_) => {
                return Err(format!("write to ROM ${bank:02X}:{addr:04X}"));
            }
            Region::Ppu(a) => self.latch.write(a, value),
            Region::CpuReg(0x4202) => {
                self.math.wrmpya = value;
            }
            Region::CpuReg(0x4203) => {
                self.math.rdmpy = u16::from(self.math.wrmpya) * u16::from(value);
                self.math.rddiv = u16::from(value);
                self.math.ready_at_clock = self.clocks + 48;
            }
            Region::CpuReg(0x4204) => {
                self.math.wrdiv = (self.math.wrdiv & 0xFF00) | u16::from(value);
            }
            Region::CpuReg(0x4205) => {
                self.math.wrdiv = (self.math.wrdiv & 0x00FF) | (u16::from(value) << 8);
            }
            Region::CpuReg(0x4206) => {
                if value == 0 {
                    self.math.rddiv = 0xFFFF;
                    self.math.rdmpy = self.math.wrdiv;
                } else {
                    self.math.rddiv = self.math.wrdiv / u16::from(value);
                    self.math.rdmpy = self.math.wrdiv % u16::from(value);
                }
                self.math.ready_at_clock = self.clocks + 96;
            }
            Region::CpuReg(0x420D) => {
                if self.trace {
                    self.memsel_writes.push(MemselWrite {
                        op: self.trace_op,
                        op_bank: self.trace_op_bank,
                        op_addr: self.trace_op_pc,
                        value,
                    });
                }
                self.memsel = value & 1 != 0;
            }
            Region::CpuReg(_) => {}
        }
        Ok(())
    }

    fn fetch(&mut self) -> Result<u8, String> {
        let bank = self.pbr;
        let addr = self.pc;
        let byte = self.read_bus(bank, addr, false)?;
        self.pc = self.pc.wrapping_add(1);
        Ok(byte)
    }

    fn fetch16(&mut self) -> Result<u16, String> {
        let lo = self.fetch()?;
        let hi = self.fetch()?;
        Ok(u16::from_le_bytes([lo, hi]))
    }

    fn push8(&mut self, value: u8) -> Result<(), String> {
        self.write(0, self.sp, value)?;
        self.sp = self.sp.wrapping_sub(1);
        Ok(())
    }

    fn pull8(&mut self) -> Result<u8, String> {
        self.sp = self.sp.wrapping_add(1);
        self.read(0, self.sp)
    }

    fn push16(&mut self, value: u16) -> Result<(), String> {
        self.push8((value >> 8) as u8)?;
        self.push8(value as u8)?;
        Ok(())
    }

    fn pull16(&mut self) -> Result<u16, String> {
        let lo = self.pull8()?;
        let hi = self.pull8()?;
        Ok(u16::from_le_bytes([lo, hi]))
    }

    fn nmi(&mut self) -> Result<(), String> {
        // The injected edge represents an already asserted NMI. I masks IRQ only.
        let vector = if self.e {
            0xFFFA
        } else {
            self.push8(self.pbr)?;
            0xFFEA
        };
        self.push16(self.pc)?;
        let saved_p = if self.e { self.p & !0x10 } else { self.p };
        self.push8(saved_p)?;
        self.set_flag(FLAG_I, true);
        self.set_flag(FLAG_D, false);
        self.pbr = 0;
        let lo = self.read(0, vector)?;
        let hi = self.read(0, vector + 1)?;
        self.pc = u16::from_le_bytes([lo, hi]);
        Ok(())
    }

    fn dp(&self, off: u8) -> u16 {
        self.d.wrapping_add(u16::from(off))
    }

    fn read_m(&mut self, bank: u8, addr: u16) -> Result<u16, String> {
        let lo = self.read(bank, addr)?;
        if self.m8() {
            Ok(u16::from(lo))
        } else {
            let hi = self.read(bank, addr.wrapping_add(1))?;
            Ok(u16::from_le_bytes([lo, hi]))
        }
    }

    fn write_m(&mut self, bank: u8, addr: u16) -> Result<(), String> {
        self.write(bank, addr, self.a as u8)?;
        if !self.m8() {
            self.write(bank, addr.wrapping_add(1), (self.a >> 8) as u8)?;
        }
        Ok(())
    }

    fn read_x_at(&mut self, bank: u8, addr: u16) -> Result<u16, String> {
        let lo = self.read(bank, addr)?;
        if self.x8() {
            Ok(u16::from(lo))
        } else {
            let hi = self.read(bank, addr.wrapping_add(1))?;
            Ok(u16::from_le_bytes([lo, hi]))
        }
    }

    fn write_xy(&mut self, bank: u8, addr: u16, value: u16) -> Result<(), String> {
        self.write(bank, addr, value as u8)?;
        if !self.x8() {
            self.write(bank, addr.wrapping_add(1), (value >> 8) as u8)?;
        }
        Ok(())
    }

    fn load_a(&mut self, value: u16) {
        // 8-bit accumulator ops change the low byte only. The high byte (B)
        // stays put. An 8-bit index load zeros the high byte, and so does
        // setting the index flag.
        if self.m8() {
            self.a = (self.a & 0xFF00) | u16::from(value as u8);
            self.set_nz_width(self.a, true);
        } else {
            self.a = value;
            self.set_nz_width(self.a, false);
        }
    }

    fn load_x(&mut self, value: u16) {
        if self.x8() {
            self.x = u16::from(value as u8);
            self.set_nz_width(self.x, true);
        } else {
            self.x = value;
            self.set_nz_width(self.x, false);
        }
    }

    fn load_y(&mut self, value: u16) {
        if self.x8() {
            self.y = u16::from(value as u8);
            self.set_nz_width(self.y, true);
        } else {
            self.y = value;
            self.set_nz_width(self.y, false);
        }
    }

    fn adc(&mut self, value: u16) -> Result<(), String> {
        if self.flag(FLAG_D) {
            return Err("decimal ADC is not part of the bench".to_string());
        }
        let eight = self.m8();
        let mask = if eight { 0xFFu32 } else { 0xFFFFu32 };
        let a = u32::from(self.a) & mask;
        let v = u32::from(value) & mask;
        let c = u32::from(self.flag(FLAG_C));
        let sum = a + v + c;
        let new = (sum & mask) as u16;
        let sign = if eight { 0x80u16 } else { 0x8000 };
        let overflow = (self.a ^ new) & (value ^ new) & sign != 0;
        if eight {
            self.a = (self.a & 0xFF00) | u16::from(new as u8);
        } else {
            self.a = new;
        }
        self.set_flag(FLAG_C, sum > mask);
        self.set_flag(FLAG_V, overflow);
        self.set_nz_width(new, eight);
        Ok(())
    }

    fn branch(&mut self, cond: bool) -> Result<(), String> {
        let rel = self.fetch()? as i8;
        if cond {
            self.pc = self.pc.wrapping_add(rel as i16 as u16);
        }
        Ok(())
    }

    fn fetch_m(&mut self) -> Result<u16, String> {
        if self.m8() {
            Ok(u16::from(self.fetch()?))
        } else {
            self.fetch16()
        }
    }

    fn fetch_x(&mut self) -> Result<u16, String> {
        if self.x8() {
            Ok(u16::from(self.fetch()?))
        } else {
            self.fetch16()
        }
    }

    fn indexed(&self, base: u16, index: u16) -> u16 {
        let idx = if self.x8() { index & 0xFF } else { index };
        base.wrapping_add(idx)
    }

    fn logic(&mut self, value: u16, kind: u8) {
        let eight = self.m8();
        let mask = if eight { 0x00FFu16 } else { 0xFFFF };
        let a = self.a & mask;
        let v = value & mask;
        let new = match kind {
            0 => a & v,
            1 => a | v,
            _ => a ^ v,
        };
        if eight {
            self.a = (self.a & 0xFF00) | (new & 0xFF);
        } else {
            self.a = new;
        }
        self.set_nz_width(new, eight);
    }

    fn shift_a(&mut self, left: bool) {
        let eight = self.m8();
        if eight {
            let b = self.a as u8;
            let (new, carry) = if left {
                (b << 1, b & 0x80 != 0)
            } else {
                (b >> 1, b & 0x01 != 0)
            };
            self.a = (self.a & 0xFF00) | u16::from(new);
            self.set_flag(FLAG_C, carry);
            self.set_nz_width(u16::from(new), true);
        } else {
            let (new, carry) = if left {
                (self.a << 1, self.a & 0x8000 != 0)
            } else {
                (self.a >> 1, self.a & 0x0001 != 0)
            };
            self.a = new;
            self.set_flag(FLAG_C, carry);
            self.set_nz_width(new, false);
        }
    }

    /// Rotate through carry. An 8-bit rotate keeps the high byte of A.
    fn rotate_a(&mut self, left: bool) {
        let eight = self.m8();
        let cin = u16::from(self.flag(FLAG_C));
        if eight {
            let b = self.a as u8;
            let (new, carry) = if left {
                let wide = (u16::from(b) << 1) | cin;
                (wide as u8, wide > 0xFF)
            } else {
                ((b >> 1) | ((cin as u8) << 7), b & 0x01 != 0)
            };
            self.a = (self.a & 0xFF00) | u16::from(new);
            self.set_flag(FLAG_C, carry);
            self.set_nz_width(u16::from(new), true);
        } else {
            let (new, carry) = if left {
                let wide = (u32::from(self.a) << 1) | u32::from(cin);
                ((wide as u16), wide > 0xFFFF)
            } else {
                ((self.a >> 1) | (cin << 15), self.a & 0x0001 != 0)
            };
            self.a = new;
            self.set_flag(FLAG_C, carry);
            self.set_nz_width(new, false);
        }
    }

    fn sbc(&mut self, value: u16) -> Result<(), String> {
        let mask = if self.m8() { 0x00FFu16 } else { 0xFFFF };
        self.adc(value ^ mask)
    }

    /// Compare A with `value`. C is set when A is above or equal. V is left alone.
    fn cmp_a(&mut self, value: u16) {
        let eight = self.m8();
        let mask = if eight { 0x00FFu16 } else { 0xFFFF };
        let a = self.a & mask;
        let m = value & mask;
        let diff = a.wrapping_sub(m);
        self.set_flag(FLAG_C, a >= m);
        self.set_flag(FLAG_Z, diff & mask == 0);
        let sign = if eight { 0x0080u16 } else { 0x8000 };
        self.set_flag(FLAG_N, diff & sign != 0);
    }

    fn cmp_index(&mut self, reg: u16, imm: u16) {
        let eight = self.x8();
        let mask = if eight { 0x00FFu16 } else { 0xFFFF };
        let a = reg & mask;
        let m = imm & mask;
        let diff = a.wrapping_sub(m);
        self.set_flag(FLAG_C, a >= m);
        self.set_flag(FLAG_Z, diff & mask == 0);
        let sign = if eight { 0x0080u16 } else { 0x8000 };
        self.set_flag(FLAG_N, diff & sign != 0);
    }

    fn bump_index(&mut self, reg: u16, down: bool) -> u16 {
        if self.x8() {
            let new = if down {
                (reg as u8).wrapping_sub(1)
            } else {
                (reg as u8).wrapping_add(1)
            };
            self.set_nz_width(u16::from(new), true);
            u16::from(new)
        } else {
            let new = if down {
                reg.wrapping_sub(1)
            } else {
                reg.wrapping_add(1)
            };
            self.set_nz_width(new, false);
            new
        }
    }

    fn bump_a(&mut self, down: bool) {
        if self.m8() {
            let new = if down {
                (self.a as u8).wrapping_sub(1)
            } else {
                (self.a as u8).wrapping_add(1)
            };
            self.a = (self.a & 0xFF00) | u16::from(new);
            self.set_nz_width(u16::from(new), true);
        } else {
            self.a = if down {
                self.a.wrapping_sub(1)
            } else {
                self.a.wrapping_add(1)
            };
            self.set_nz_width(self.a, false);
        }
    }

    /// Increment or decrement an absolute cell. A is preserved. Flags follow
    /// the value that was written.
    fn rmw(&mut self, bank: u8, addr: u16, inc: bool) -> Result<(), String> {
        let value = self.read_m(bank, addr)?;
        let new = if self.m8() {
            let b = value as u8;
            u16::from(if inc {
                b.wrapping_add(1)
            } else {
                b.wrapping_sub(1)
            })
        } else if inc {
            value.wrapping_add(1)
        } else {
            value.wrapping_sub(1)
        };
        let saved = self.a;
        self.a = new;
        self.write_m(bank, addr)?;
        self.set_nz_width(new, self.m8());
        self.a = saved;
        Ok(())
    }

    fn step(&mut self) -> Result<(), String> {
        let op_pc = self.pc;
        let op_bank = self.pbr;
        let op = self.fetch()?;
        if self.trace {
            self.trace_op = op;
            self.trace_op_bank = op_bank;
            self.trace_op_pc = op_pc;
        }
        let fail = |this: &Self, detail: &str| {
            let at = if op_pc >= 0x8000 {
                usize::from(op_pc - 0x8000)
            } else {
                0
            };
            let end = (at + 8).min(this.rom.len());
            let bytes: String = this.rom[at..end]
                .iter()
                .map(|b| format!("{b:02X}"))
                .collect::<Vec<_>>()
                .join(" ");
            Err(format!(
                "{detail} at ${:02X}:{:04X} opcode ${op:02X} after {} steps, bytes {bytes}",
                op_bank, op_pc, this.steps
            ))
        };
        match op {
            0x18 => self.set_flag(FLAG_C, false),
            0x38 => self.set_flag(FLAG_C, true),
            0x58 => self.set_flag(FLAG_I, false),
            0x78 => self.set_flag(FLAG_I, true),
            // The benches execute CLD. ADC and SBC in this core stay binary.
            0xD8 => self.set_flag(FLAG_D, false),
            0xC2 => {
                let mask = self.fetch()?;
                self.write_p(self.p & !mask);
            }
            0xE2 => {
                let mask = self.fetch()?;
                self.write_p(self.p | mask);
            }
            0xFB => {
                let c = self.flag(FLAG_C);
                let e = self.e;
                self.e = c;
                self.set_flag(FLAG_C, e);
                if self.e {
                    self.set_flag(FLAG_M, true);
                    self.set_flag(FLAG_X, true);
                    self.sp = 0x0100 | (self.sp & 0xFF);
                }
                self.write_p(self.p);
            }
            0xEA => {}
            0xEB => {
                self.a = self.a.rotate_left(8);
                self.set_nz_width(u16::from(self.a as u8), true);
            }
            0xA9 => {
                let value = if self.m8() {
                    u16::from(self.fetch()?)
                } else {
                    self.fetch16()?
                };
                self.load_a(value);
            }
            0xA2 => {
                let value = if self.x8() {
                    u16::from(self.fetch()?)
                } else {
                    self.fetch16()?
                };
                self.load_x(value);
            }
            0xA0 => {
                let value = if self.x8() {
                    u16::from(self.fetch()?)
                } else {
                    self.fetch16()?
                };
                self.load_y(value);
            }
            0xAD => {
                let addr = self.fetch16()?;
                let value = self.read_m(self.dbr, addr)?;
                self.load_a(value);
            }
            0xA5 => {
                let off = self.fetch()?;
                let addr = self.dp(off);
                let value = self.read_m(0, addr)?;
                self.load_a(value);
            }
            0xAE | 0xBE => {
                let base = self.fetch16()?;
                let addr = if op == 0xBE {
                    self.indexed(base, self.y)
                } else {
                    base
                };
                let value = self.read_x_at(self.dbr, addr)?;
                self.load_x(value);
            }
            0xAC => {
                let addr = self.fetch16()?;
                let value = self.read_x_at(self.dbr, addr)?;
                self.load_y(value);
            }
            0xBC => {
                let base = self.fetch16()?;
                let index = if self.x8() { self.x & 0xFF } else { self.x };
                let address = (u32::from(self.dbr) << 16) + u32::from(base) + u32::from(index);
                let value = self.read_indexed_address(address, self.x8())?;
                self.load_y(value);
            }
            0x8D => {
                let addr = self.fetch16()?;
                self.write_m(self.dbr, addr)?;
            }
            0x85 => {
                let off = self.fetch()?;
                let addr = self.dp(off);
                self.write_m(0, addr)?;
            }
            0x99 => {
                let base = self.fetch16()?;
                let addr = base.wrapping_add(self.y & if self.x8() { 0xFF } else { 0xFFFF });
                self.write_m(self.dbr, addr)?;
            }
            0x86 => {
                let off = self.fetch()?;
                let addr = self.dp(off);
                self.write_xy(0, addr, self.x)?;
            }
            0x84 => {
                let off = self.fetch()?;
                let addr = self.dp(off);
                self.write_xy(0, addr, self.y)?;
            }
            0x64 => {
                let off = self.fetch()?;
                let addr = self.dp(off);
                self.write(0, addr, 0)?;
                if !self.m8() {
                    self.write(0, addr.wrapping_add(1), 0)?;
                }
            }
            0x9C => {
                let addr = self.fetch16()?;
                self.write(self.dbr, addr, 0)?;
                if !self.m8() {
                    self.write(self.dbr, addr.wrapping_add(1), 0)?;
                }
            }
            0x9E => {
                let base = self.fetch16()?;
                let addr = self.indexed(base, self.x);
                self.write(self.dbr, addr, 0)?;
                if !self.m8() {
                    self.write(self.dbr, addr.wrapping_add(1), 0)?;
                }
            }
            0xB8 => self.p &= !FLAG_V,
            0x65 => {
                let off = self.fetch()?;
                let addr = self.dp(off);
                let value = self.read_m(0, addr)?;
                self.adc(value)?;
            }
            0xEE | 0xCE => {
                let addr = self.fetch16()?;
                self.rmw(self.dbr, addr, op == 0xEE)?;
            }
            0xE6 | 0xC6 => {
                let off = self.fetch()?;
                self.rmw(0, self.dp(off), op == 0xE6)?;
            }
            0xC5 => {
                let off = self.fetch()?;
                let value = self.read_m(0, self.dp(off))?;
                self.cmp_a(value);
            }
            0x48 => {
                if self.m8() {
                    self.push8(self.a as u8)?;
                } else {
                    self.push16(self.a)?;
                }
            }
            0x68 => {
                let value = if self.m8() {
                    u16::from(self.pull8()?)
                } else {
                    self.pull16()?
                };
                self.load_a(value);
            }
            0x08 => self.push8(self.p)?,
            0x28 => {
                let p = self.pull8()?;
                self.write_p(p);
            }
            0x8B => self.push8(self.dbr)?,
            0xAB => {
                self.dbr = self.pull8()?;
                self.set_nz_width(u16::from(self.dbr), true);
            }
            0x4B => self.push8(self.pbr)?,
            0x0B => self.push16(self.d)?,
            0x2B => {
                self.d = self.pull16()?;
                self.set_nz_width(self.d, false);
            }
            0x5B => {
                self.d = self.a;
                self.set_nz_width(self.d, false);
            }
            0x7B => {
                self.a = self.d;
                self.set_nz_width(self.a, false);
            }
            0x9A => {
                // Native TXS copies X. An 8-bit index has a zero high byte,
                // so the stack lands in page 0. Emulation keeps page 1.
                if self.e {
                    self.sp = (self.sp & 0xFF00) | (self.x & 0xFF);
                } else {
                    self.sp = self.x;
                }
            }
            0x20 => {
                let target = self.fetch16()?;
                let ret = self.pc.wrapping_sub(1);
                self.push16(ret)?;
                self.pc = target;
            }
            0x60 => {
                self.pc = self.pull16()?.wrapping_add(1);
            }
            0x40 => {
                let p = self.pull8()?;
                self.write_p(p);
                self.pc = self.pull16()?;
                if !self.e {
                    self.pbr = self.pull8()?;
                }
            }
            0x4C => {
                self.pc = self.fetch16()?;
            }
            0x5C => {
                let addr = self.fetch16()?;
                let bank = self.fetch()?;
                self.pbr = bank;
                self.pc = addr;
            }
            0x0A => self.shift_a(true),
            0x4A => self.shift_a(false),
            0x29 => {
                let value = self.fetch_m()?;
                self.logic(value, 0);
            }
            0x09 => {
                let value = self.fetch_m()?;
                self.logic(value, 1);
            }
            0x49 => {
                let value = self.fetch_m()?;
                self.logic(value, 2);
            }
            0x0D => {
                let addr = self.fetch16()?;
                let value = self.read_m(self.dbr, addr)?;
                self.logic(value, 1);
            }
            0x2D => {
                let addr = self.fetch16()?;
                let value = self.read_m(self.dbr, addr)?;
                self.logic(value, 0);
            }
            0x5D => {
                let base = self.fetch16()?;
                let value = self.read_m(self.dbr, self.indexed(base, self.x))?;
                self.logic(value, 2);
            }
            0x45 => {
                let off = self.fetch()?;
                let value = self.read_m(0, self.dp(off))?;
                self.logic(value, 2);
            }
            0x4D => {
                let addr = self.fetch16()?;
                let value = self.read_m(self.dbr, addr)?;
                self.logic(value, 2);
            }
            0xE9 => {
                let value = self.fetch_m()?;
                self.sbc(value)?;
            }
            0xED => {
                let addr = self.fetch16()?;
                let value = self.read_m(self.dbr, addr)?;
                self.sbc(value)?;
            }
            0xE5 => {
                let off = self.fetch()?;
                let addr = self.dp(off);
                let value = self.read_m(0, addr)?;
                self.sbc(value)?;
            }
            0xFD | 0xF9 => {
                let base = self.fetch16()?;
                let addr = self.indexed(base, if op == 0xFD { self.x } else { self.y });
                let value = self.read_m(self.dbr, addr)?;
                self.sbc(value)?;
            }
            0xBD => {
                let base = self.fetch16()?;
                let addr = self.indexed(base, self.x);
                let value = self.read_m(self.dbr, addr)?;
                self.load_a(value);
            }
            0xB9 => {
                let base = self.fetch16()?;
                let addr = self.indexed(base, self.y);
                let value = self.read_m(self.dbr, addr)?;
                self.load_a(value);
            }
            0x89 => {
                // 65816 BIT #imm updates ONLY Z (N and V remain unchanged!).
                let imm = self.fetch_m()?;
                let masked = if self.m8() {
                    (self.a & 0xFF) & (imm & 0xFF)
                } else {
                    self.a & imm
                };
                self.set_flag(FLAG_Z, masked == 0);
            }
            0xA7 | 0xB7 => {
                let off = self.fetch()?;
                let ptr = self.dp(off);
                let lo = u32::from(self.read(0, ptr)?);
                let hi = u32::from(self.read(0, ptr.wrapping_add(1))?);
                let bank = u32::from(self.read(0, ptr.wrapping_add(2))?);
                let index = if op == 0xA7 { 0 } else { u32::from(self.y) };
                let address = (bank << 16) | (hi << 8) | lo;
                let effective = address.wrapping_add(index) & 0x00FF_FFFF;
                let mut value = u16::from(self.read((effective >> 16) as u8, effective as u16)?);
                if !self.m8() {
                    let next = effective.wrapping_add(1) & 0x00FF_FFFF;
                    value |= u16::from(self.read((next >> 16) as u8, next as u16)?) << 8;
                }
                self.load_a(value);
            }
            0x87 | 0x97 => {
                let off = self.fetch()?;
                let ptr = self.dp(off);
                let lo = u32::from(self.read(0, ptr)?);
                let hi = u32::from(self.read(0, ptr.wrapping_add(1))?);
                let bank = u32::from(self.read(0, ptr.wrapping_add(2))?);
                let index = if op == 0x87 { 0 } else { u32::from(self.y) };
                let address = (bank << 16) | (hi << 8) | lo;
                let effective = address.wrapping_add(index) & 0x00FF_FFFF;
                self.write((effective >> 16) as u8, effective as u16, self.a as u8)?;
                if !self.m8() {
                    let next = effective.wrapping_add(1) & 0x00FF_FFFF;
                    self.write((next >> 16) as u8, next as u16, (self.a >> 8) as u8)?;
                }
            }
            0xAF | 0xBF | 0xDF => {
                let low = u32::from(self.fetch16()?);
                let bank = u32::from(self.fetch()?);
                let index = if op == 0xAF { 0 } else { u32::from(self.x) };
                let address = (bank << 16) + low + index;
                let mut value = u16::from(self.read((address >> 16) as u8, address as u16)?);
                if !self.m8() {
                    let next = address + 1;
                    value |= u16::from(self.read((next >> 16) as u8, next as u16)?) << 8;
                }
                if op == 0xDF { self.cmp_a(value); } else { self.load_a(value); }
            }
            0x8F | 0x9F => {
                let low = u32::from(self.fetch16()?);
                let bank = u32::from(self.fetch()?);
                let index = if op == 0x8F { 0 } else { u32::from(self.x) };
                let address = (bank << 16) + low + index;
                self.write((address >> 16) as u8, address as u16, self.a as u8)?;
                if !self.m8() {
                    let next = address + 1;
                    self.write((next >> 16) as u8, next as u16, (self.a >> 8) as u8)?;
                }
            }
            0x9D => {
                let base = self.fetch16()?;
                let addr = self.indexed(base, self.x);
                self.write_m(self.dbr, addr)?;
            }
            0x8C => {
                let addr = self.fetch16()?;
                self.write_xy(self.dbr, addr, self.y)?;
            }
            0x8E => {
                let addr = self.fetch16()?;
                self.write_xy(self.dbr, addr, self.x)?;
            }
            0xAA => self.load_x(self.a),
            0x8A => self.load_a(self.x),
            0xA8 => self.load_y(self.a),
            0x98 => self.load_a(self.y),
            0xE8 => self.x = self.bump_index(self.x, false),
            0xCA => self.x = self.bump_index(self.x, true),
            0xC8 => self.y = self.bump_index(self.y, false),
            0x88 => self.y = self.bump_index(self.y, true),
            0xE0 => {
                let imm = self.fetch_x()?;
                self.cmp_index(self.x, imm);
            }
            0xC4 => {
                let off = self.fetch()?;
                let value = self.read_x_at(0, self.dp(off))?;
                self.cmp_index(self.y, value);
            }
            0xCC => {
                let addr = self.fetch16()?;
                let value = self.read_x_at(self.dbr, addr)?;
                self.cmp_index(self.y, value);
            }
            0xC0 => {
                let imm = self.fetch_x()?;
                self.cmp_index(self.y, imm);
            }
            0x1A => self.bump_a(false),
            0x3A => self.bump_a(true),
            0x2A => self.rotate_a(true),
            0x6A => self.rotate_a(false),
            0x69 => {
                let value = self.fetch_m()?;
                self.adc(value)?;
            }
            0x7D | 0x79 => {
                let base = self.fetch16()?;
                let addr = self.indexed(base, if op == 0x7D { self.x } else { self.y });
                let value = self.read_m(self.dbr, addr)?;
                self.adc(value)?;
            }
            0x77 => {
                let off = self.fetch()?;
                let ptr = self.dp(off);
                // Long indirect pointers stay in bank zero, without emulation page wrapping.
                let lo = self.read(0, ptr)?;
                let hi = self.read(0, ptr.wrapping_add(1))?;
                let bank = self.read(0, ptr.wrapping_add(2))?;
                let address = u32::from_le_bytes([lo, hi, bank, 0]);
                let index = if self.x8() { self.y & 0xFF } else { self.y };
                let value = self.read_indexed_address(address + u32::from(index), self.m8())?;
                self.adc(value)?;
            }
            0x6D => {
                let addr = self.fetch16()?;
                let value = self.read_m(self.dbr, addr)?;
                self.adc(value)?;
            }
            0xC9 => {
                let value = self.fetch_m()?;
                self.cmp_a(value);
            }
            0xCD | 0xDD => {
                let base = self.fetch16()?;
                let addr = if op == 0xDD { self.indexed(base, self.x) } else { base };
                let value = self.read_m(self.dbr, addr)?;
                self.cmp_a(value);
            }
            0xB2 => {
                let off = self.fetch()?;
                let ptr = self.dp(off);
                let lo = self.read(0, ptr)?;
                let hi = self.read(0, ptr.wrapping_add(1))?;
                let addr = u16::from_le_bytes([lo, hi]);
                let value = self.read_m(self.dbr, addr)?;
                self.load_a(value);
            }
            0x80 => self.branch(true)?,
            0x90 => self.branch(!self.flag(FLAG_C))?,
            0xB0 => self.branch(self.flag(FLAG_C))?,
            0xF0 => self.branch(self.flag(FLAG_Z))?,
            0xD0 => self.branch(!self.flag(FLAG_Z))?,
            0x30 => self.branch(self.flag(FLAG_N))?,
            0x10 => self.branch(!self.flag(FLAG_N))?,
            0x70 => self.branch(self.flag(FLAG_V))?,
            0x50 => self.branch(!self.flag(FLAG_V))?,
            other => return fail(self, &format!("unimplemented opcode ${other:02X}")),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opcode_cpu(opcode: &[u8]) -> Cpu {
        let mut rom = vec![0; 4 * 32768];
        rom[..5].copy_from_slice(&[0xA9, 1, 0x8D, 0x10, 0]);
        rom[0x100..0x100 + opcode.len()].copy_from_slice(opcode);
        rom[0x7FFC..0x7FFE].copy_from_slice(&0x8000_u16.to_le_bytes());
        let mut cpu = Cpu::run_traced(
            &rom,
            &RunOptions {
                fast: false,
                nmi_at: None,
                bad_nmi: false,
            },
        )
        .unwrap();
        cpu.pc = 0x8100;
        cpu
    }

    #[test]
    fn ldy_absolute_indexed_uses_x_width_and_traces_carried_rom_reads() {
        let mut cpu = opcode_cpu(&[0xBC, 0xFF, 0xFF]);
        cpu.e = false;
        cpu.p = FLAG_M | FLAG_C;
        cpu.x = 0x8001;
        cpu.rom[0x8000..0x8002].copy_from_slice(&[0x34, 0x80]);
        cpu.step().unwrap();
        assert_eq!(cpu.y, 0x8034);
        assert_eq!(cpu.p & (FLAG_N | FLAG_Z | FLAG_C), FLAG_N | FLAG_C);
        assert_eq!(
            cpu.rom_reads
                .iter()
                .map(|r| (r.op, r.op_bank, r.op_addr, r.bank, r.addr))
                .collect::<Vec<_>>(),
            [(0xBC, 0, 0x8100, 1, 0x8000), (0xBC, 0, 0x8100, 1, 0x8001)]
        );

        cpu.pc = 0x8100;
        cpu.p = FLAG_X;
        cpu.x = 1;
        cpu.dbr = 0x7E;
        cpu.wram[0x10001] = 0x80;
        cpu.step().unwrap();
        assert_eq!(cpu.y, 0);
        assert_eq!(cpu.p & (FLAG_N | FLAG_Z), FLAG_Z);
    }

    #[test]
    fn adc_long_indirect_wraps_pointer_and_carries_the_word_read() {
        let mut cpu = opcode_cpu(&[0x77, 1]);
        cpu.e = false;
        cpu.p = FLAG_C;
        cpu.d = 0xFFFE;
        cpu.dbr = 0x40;
        cpu.y = 0x0101;
        cpu.a = 0x7FFE;
        // Bank-zero pointer at $FFFF encodes $7E:FEFE.
        cpu.rom[0x7FFF] = 0xFE;
        cpu.wram[0..2].copy_from_slice(&[0xFE, 0x7E]);
        cpu.wram[0xFFFF] = 1;
        cpu.wram[0x10000] = 0;
        cpu.step().unwrap();
        assert_eq!(cpu.a, 0x8000);
        assert_eq!(cpu.p & (FLAG_N | FLAG_V | FLAG_Z | FLAG_C), FLAG_N | FLAG_V);
    }

    #[test]
    fn adc_long_indirect_does_not_page_wrap_in_emulation_and_wraps_bus() {
        let mut cpu = opcode_cpu(&[0x77, 0xFF]);
        cpu.y = 1;
        cpu.a = 0xBEFF;
        cpu.wram[0xFF..0x102].fill(0xFF);
        cpu.wram[0] = 1;
        cpu.step().unwrap();
        assert_eq!(cpu.a, 0xBE00);
        assert_eq!(cpu.p & (FLAG_N | FLAG_V | FLAG_Z | FLAG_C), FLAG_Z | FLAG_C);
    }

    #[test]
    fn adc_long_indirect_traces_both_bytes_in_the_pointer_bank() {
        let mut cpu = opcode_cpu(&[0x77, 0x20]);
        cpu.e = false;
        cpu.p = FLAG_X;
        cpu.d = 0x101;
        cpu.a = 0;
        cpu.y = 2;
        cpu.wram[0x121..0x124].copy_from_slice(&[0, 0x82, 0x80]);
        cpu.rom[0x202..0x204].copy_from_slice(&[0x76, 0x98]);
        cpu.memsel = true;
        cpu.step().unwrap();
        assert_eq!(cpu.a, 0x9876);
        assert_eq!(
            cpu.rom_reads
                .iter()
                .map(|r| (r.op, r.bank, r.addr, r.memsel))
                .collect::<Vec<_>>(),
            [(0x77, 0x80, 0x8202, true), (0x77, 0x80, 0x8203, true)]
        );
    }

    #[test]
    fn indexed_reads_preserve_bus_and_decimal_faults() {
        let mut cpu = opcode_cpu(&[0xBC, 0, 0, 0x77, 0x20]);
        cpu.dbr = 0x40;
        assert!(cpu.step().unwrap_err().contains("unmapped $40:0000"));
        cpu.wram[0x22] = 0x40;
        assert!(cpu.step().unwrap_err().contains("unmapped $40:0000"));
        cpu.pc = 0x8103;
        cpu.wram[0x22] = 0;
        cpu.set_flag(FLAG_D, true);
        assert!(cpu.step().unwrap_err().contains("decimal ADC"));
    }

    #[test]
    fn setting_the_index_flag_drops_the_high_byte() {
        let mut rom = vec![0u8; 32 * 1024];
        let prog = [
            0x78, 0x18, 0xFB, // SEI CLC XCE
            0xC2, 0x30, // REP #$30
            0xA2, 0x34, 0x12, // LDX #$1234
            0xA0, 0xCD, 0xAB, // LDY #$ABCD
            0xE2, 0x10, // SEP #$10
            0xC2, 0x20, // REP #$20
            0x8A, // TXA
            0x8D, 0x00, 0x04, // STA $0400
            0x98, // TYA
            0x8D, 0x02, 0x04, // STA $0402
            0xC2, 0x10, // REP #$10
            0x8A, // TXA
            0x8D, 0x04, 0x04, // STA $0404
            0xC2, 0x30, // REP #$30
            0xA2, 0xFF, 0x01, // LDX #$01FF
            0x9A, // TXS
            0xA2, 0xAA, 0x12, // LDX #$12AA
            0xE2, 0x10, // SEP #$10
            0x9A, // TXS
            0xC2, 0x20, // REP #$20
            0xA9, 0xEF, 0xBE, // LDA #$BEEF
            0x48, // PHA
            0xC2, 0x30, // REP #$30
            0xA2, 0x34, 0x12, // LDX #$1234
            0x38, // SEC
            0xFB, // XCE
            0x18, // CLC
            0xFB, // XCE
            0xC2, 0x30, // REP #$30
            0x8A, // TXA
            0x8D, 0x06, 0x04, // STA $0406
            0xA2, 0x34, 0x12, // LDX #$1234
            0xA9, 0x30, 0x00, // LDA #$0030
            0x48, // PHA
            0x28, // PLP
            0xC2, 0x20, // REP #$20
            0x8A, // TXA
            0x8D, 0x08, 0x04, // STA $0408
            0xE2, 0x20, // SEP #$20
            0xA9, 0x01, // LDA #$01
            0x8D, 0x10, 0x00, // STA $0010
            0x80, 0xFE, // BRA *
        ];
        rom[..prog.len()].copy_from_slice(&prog);
        rom[0x7FFC] = 0x00;
        rom[0x7FFD] = 0x80;
        let cpu = Cpu::run(
            &rom,
            &RunOptions {
                fast: false,
                nmi_at: None,
                bad_nmi: false,
            },
        )
        .unwrap();
        let word = |off: usize| u16::from_le_bytes([cpu.wram[off], cpu.wram[off + 1]]);
        assert_eq!(word(0x0400), 0x0034);
        assert_eq!(word(0x0402), 0x00CD);
        assert_eq!(word(0x0404), 0x0034);
        assert_eq!(cpu.wram[0x00AA], 0xBE);
        assert_eq!(cpu.wram[0x00A9], 0xEF);
        assert_eq!(cpu.wram[0x01AA], 0x00);
        assert_eq!(word(0x0406), 0x0034);
        assert_eq!(word(0x0408), 0x0034);
    }

    #[test]
    fn nmi_with_irq_mask_set_returns_to_interrupted_program() {
        for (step, vector) in [(1, 0x7FFA), (3, 0x7FEA)] {
            let mut rom = vec![0u8; 32 * 1024];
            // SEI, CLC, XCE, LDA #1, STA $0010 (done).
            rom[..8].copy_from_slice(&[0x78, 0x18, 0xFB, 0xA9, 1, 0x8D, 0x10, 0]);
            // Preserve A, store a handler marker, restore A, RTI.
            rom[0x100..0x108].copy_from_slice(&[0x48, 0xA9, 7, 0x8D, 0x11, 0, 0x68, 0x40]);
            rom[0x7FFC..0x7FFE].copy_from_slice(&0x8000u16.to_le_bytes());
            rom[vector..vector + 2].copy_from_slice(&0x8100u16.to_le_bytes());
            let cpu = Cpu::run(
                &rom,
                &RunOptions {
                    fast: false,
                    nmi_at: Some(step),
                    bad_nmi: false,
                },
            )
            .unwrap();
            assert_eq!(&cpu.wram[0x10..0x12], &[1, 7]);
            assert_eq!(cpu.sp, 0x01FF);
        }
    }

    #[test]
    fn long_indexed_word_can_cross_the_wram_bank_boundary() {
        let mut rom = vec![0; 32768];
        let code = [
            0x18, 0xfb, 0xc2, 0x30, // CLC, XCE, REP #$30
            0xa2, 1, 0, 0xa9, 0xab, 0xcd, // LDX #1, LDA #$cdab
            0x9f, 0xfe, 0xff, 0x7e, // STA $7efffe,X
            0x9f, 0x00, 0x00, 0x7f, // STA $7f0000,X
            0xa9, 1, 0, 0x8d, 0x10, 0, // signal done
        ];
        rom[..code.len()].copy_from_slice(&code);
        rom[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
        let cpu = Cpu::run(&rom, &RunOptions { fast: false, nmi_at: None, bad_nmi: false }).unwrap();
        assert_eq!(&cpu.wram[0xffff..0x10003], &[0xab, 0xcd, 0xab, 0xcd]);
    }

    fn run_dbr_store(bank: u8) -> Cpu {
        let mut rom = vec![0u8; 32 * 1024];
        let prog = [
            0x78, 0x18, 0xFB, // SEI CLC XCE
            0xA9, bank, // LDA #bank
            0x48, 0xAB, // PHA PLB
            0xA9, 0x11, // LDA #$11
            0x8D, 0x00, 0x21, // STA $2100
            0xA9, 0x22, // LDA #$22
            0x8D, 0x00, 0x42, // STA $4200
            0xA9, 0x01, // LDA #$01
            0x8D, 0x10, 0x00, // STA $0010
            0x80, 0xFE, // BRA *
        ];
        rom[..prog.len()].copy_from_slice(&prog);
        rom[0x7FFC] = 0x00;
        rom[0x7FFD] = 0x80;
        Cpu::run(
            &rom,
            &RunOptions {
                fast: false,
                nmi_at: None,
                bad_nmi: false,
            },
        )
        .unwrap()
    }

    #[test]
    fn work_ram_at_an_io_address_is_not_charged_as_io() {
        let io = run_dbr_store(0x00);
        let mirror = run_dbr_store(0x80);
        let wram = run_dbr_store(0x7E);
        assert_eq!(io.wram[0x0010], 1);
        assert_eq!(wram.wram[0x0010], 1);
        assert_eq!(io.wram[0x2100], 0);
        assert_eq!(io.wram[0x4200], 0);
        assert_eq!(mirror.wram[0x2100], 0);
        assert_eq!(wram.wram[0x2100], 0x11);
        assert_eq!(wram.wram[0x4200], 0x22);
        assert_eq!(mirror.clocks, io.clocks);
        assert_eq!(wram.clocks, io.clocks + 4);
    }

    #[test]
    fn sta_long_and_5a22_hardware_divider_enforce_ready_timing() {
        let mut rom = vec![0u8; 32 * 1024];
        let prog = [
            0x78, 0x18, 0xFB, // SEI CLC XCE
            0xC2, 0x20, // REP #$20 (.a16)
            0xA9, 0xFE, 0xFF, // LDA #$FFFE (65534)
            0x8F, 0x04, 0x42, 0x00, // STA f:$004204 (WRDIVL/H)
            0xE2, 0x20, // SEP #$20 (.a8)
            0xA9, 0xFF, // LDA #$FF (255)
            0x8F, 0x06, 0x42, 0x00, // STA f:$004206 (WRDIVB)
            0xEA, 0xEA, 0xEA, 0xEA, 0xEA, 0xEA, 0xEA, 0xEA, // 8x NOP
            0xC2, 0x20, // REP #$20
            0xAF, 0x14, 0x42, 0x00, // LDA f:$004214 (RDDIV = 256)
            0x8F, 0x00, 0x04, 0x7E, // STA f:$7E0400
            0xAF, 0x16, 0x42, 0x00, // LDA f:$004216 (RDMPY = 254)
            0x8F, 0x02, 0x04, 0x7E, // STA f:$7E0402
            0xE2, 0x20, // SEP #$20
            0xA9, 0x01, // LDA #$01
            0x8D, 0x10, 0x00, // STA $0010
            0x80, 0xFE, // BRA *
        ];
        rom[..prog.len()].copy_from_slice(&prog);
        rom[0x7FFC..0x7FFE].copy_from_slice(&0x8000u16.to_le_bytes());
        let cpu = Cpu::run(
            &rom,
            &RunOptions {
                fast: false,
                nmi_at: None,
                bad_nmi: false,
            },
        )
        .unwrap();
        assert_eq!(u16::from_le_bytes([cpu.wram[0x0400], cpu.wram[0x0401]]), 256);
        assert_eq!(u16::from_le_bytes([cpu.wram[0x0402], cpu.wram[0x0403]]), 254);

        // Reading $4214 immediately without waiting for the 16-cycle divide must fail.
        let mut early = vec![0u8; 32 * 1024];
        let bad = [
            0x78, 0x18, 0xFB, 0xC2, 0x20, 0xA9, 0x10, 0x00, 0x8F, 0x04, 0x42, 0x00, 0xE2, 0x20,
            0xA9, 0x03, 0x8F, 0x06, 0x42, 0x00, 0xAF, 0x14, 0x42, 0x00, 0xA9, 0x01, 0x8D, 0x10,
            0x00, 0x80, 0xFE,
        ];
        early[..bad.len()].copy_from_slice(&bad);
        early[0x7FFC..0x7FFE].copy_from_slice(&0x8000u16.to_le_bytes());
        let err = Cpu::run(
            &early,
            &RunOptions {
                fast: false,
                nmi_at: None,
                bad_nmi: false,
            },
        )
        .err()
        .expect("early read of $4214 should fail");
        assert!(err.contains("5A22 math register $4214"));
    }
}
