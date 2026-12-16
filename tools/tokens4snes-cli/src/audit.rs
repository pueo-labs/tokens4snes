//! Language rules for cartridge source.
//!
//! The same six rules are stated in `tools/audit/auditor.s`. This module is
//! what CI runs. The 65816 file is assembled here so it cannot rot, and a
//! headless emulator runs that binary in a later wave (decision D14).

#[allow(unused_imports)]
use crate::sfc::PlainCanonical;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const SOURCE_READ_CAP: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub rule: &'static str,
    pub path: String,
    pub line: usize,
    pub detail: String,
}

pub fn audit_repo(repo: &Path) -> Result<String, String> {
    let mut violations = Vec::new();
    audit_tree(&repo.join("src"), &mut violations)?;
    if repo.join("examples").is_dir() {
        audit_tree(&repo.join("examples"), &mut violations)?;
    }
    audit_tree(&repo.join("tools/audit"), &mut violations)?;
    for rel in git_visible(repo)? {
        if forbidden_tracked(&rel) {
            violations.push(Violation {
                rule: "R5",
                path: rel,
                line: 0,
                detail: "tracked weight or ROM image".to_string(),
            });
        }
    }
    if !violations.is_empty() {
        return Err(format_violations(&violations));
    }
    assemble_auditor(repo)?;
    let planted = planted_self_test()?;
    Ok(format!(
        "audit passed ({}), {planted}",
        count_sources(repo)?
    ))
}

pub fn audit_tree(dir: &Path, out: &mut Vec<Violation>) -> Result<(), String> {
    if !dir.exists() {
        return Err(format!("missing source directory {}", dir.display()));
    }
    let mut files = Vec::new();
    walk(dir, &mut files, 0)?;
    files.sort();
    for path in files {
        if dir.file_name().is_some_and(|d| d == "src") && path.starts_with(dir.join("audio")) {
            let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            let parsed = if meta.is_file() && path.extension().is_some_and(|e| e == "spcasm") {
                let bytes = crate::sfc::read_capped(&path, 16384)?;
                let text = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
                crate::sound::assemble(text).map(|_| ())
            } else {
                Err("expected regular native SPC700 .spcasm source".into())
            };
            if let Err(detail) = parsed {
                out.push(Violation {
                    rule: "R6",
                    path: path.display().to_string(),
                    line: 0,
                    detail,
                });
            }
            continue;
        }
        scan_file(&path, out)?;
    }
    Ok(())
}

fn scan_file(path: &Path, out: &mut Vec<Violation>) -> Result<(), String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("metadata {}: {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        out.push(Violation {
            rule: "R1",
            path: path.display().to_string(),
            line: 0,
            detail: "cartridge source is a symlink".to_string(),
        });
        return Ok(());
    }
    // A fifo or device would block or hang if it were opened.
    if !meta.file_type().is_file() {
        out.push(Violation {
            rule: "R1",
            path: path.display().to_string(),
            line: 0,
            detail: "cartridge source is not a regular file".to_string(),
        });
        return Ok(());
    }
    let ext = ext_of(path);
    let rel = path.display().to_string();
    if ext != "s" && ext != "inc" {
        out.push(Violation {
            rule: "R1",
            path: rel,
            line: 0,
            detail: format!("cartridge source ended in .{ext}"),
        });
        return Ok(());
    }
    let bytes = crate::sfc::read_capped(path, SOURCE_READ_CAP)
        .map_err(|e| format!("read {}: {e}", path.display()))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| format!("read {}: source is not UTF-8", path.display()))?;
    if ext == "s" && !selects_65816(&text) {
        out.push(Violation {
            rule: "R6",
            path: rel.clone(),
            line: 0,
            detail: "cart .s file does not select the 65816".to_string(),
        });
    }
    for (idx, line) in text.lines().enumerate() {
        let code = code_portion(line);
        let lower = lower_code(&code);
        if let Some(detail) = runtime_directive(&lower) {
            out.push(Violation {
                rule: "R2",
                path: rel.clone(),
                line: idx + 1,
                detail: detail.to_string(),
            });
        }
        // A backslash is an escape once `.feature string_escapes` is on, so
        // `\x2e\x2e` is `..`. An unquoted argument can be a `.define` that
        // expands to a path outside the tree. ca65 accepts both forms.
        match directive_path(&code, ".incbin") {
            Some(PathArg::Quoted(inc))
                if (inc.starts_with("tables/") || inc.contains("/tables/"))
                    // has_root: Windows calls `/x` relative because it lacks a drive.
                    && !Path::new(&inc).has_root()
                    && !Path::new(&inc).is_absolute()
                    && !inc.contains("..")
                    && !inc.contains('\\') => {}
            Some(PathArg::Quoted(inc)) => {
                out.push(Violation {
                    rule: "R3",
                    path: rel.clone(),
                    line: idx + 1,
                    detail: format!(".incbin \"{inc}\" is outside tables/"),
                });
            }
            Some(PathArg::Unquoted) => {
                out.push(Violation {
                    rule: "R3",
                    path: rel.clone(),
                    line: idx + 1,
                    detail: ".incbin argument is not a string".to_string(),
                });
            }
            None => {}
        }
        // ca65 joins an include name onto the source directory. "../" leaves
        // that directory. A leading "/" is rejected so an empty include-path
        // entry cannot open an absolute file.
        match directive_path(&code, ".include") {
            Some(PathArg::Quoted(inc))
                if inc.contains("..") || inc.starts_with('/') || inc.contains('\\') =>
            {
                out.push(Violation {
                    rule: "R3",
                    path: rel.clone(),
                    line: idx + 1,
                    detail: format!(".include \"{inc}\" leaves the source tree"),
                });
            }
            Some(PathArg::Unquoted) => {
                out.push(Violation {
                    rule: "R3",
                    path: rel.clone(),
                    line: idx + 1,
                    detail: ".include argument is not a string".to_string(),
                });
            }
            _ => {}
        }
    }
    flag_coprocessor(path, &text, &rel, out);
    Ok(())
}

fn selects_65816(text: &str) -> bool {
    text.lines().any(|line| {
        let code = code_portion(line).to_ascii_lowercase();
        cpu_choice(&code) == Some(Cpu::M65816)
    })
}

/// cc65 runtime imports and macro packages. `.import` does not match
/// `.importzp` once the character after the word is checked, so both are listed.
fn runtime_directive(lower_code: &str) -> Option<&'static str> {
    const WORDS: &[(&str, &str)] = &[
        (".autoimport", "cc65 .autoimport"),
        (".forceimport", "cc65 .forceimport"),
        (".importzp", "cc65 runtime import"),
        (".import", "cc65 runtime import"),
        (".macpack", "cc65 .macpack"),
    ];
    WORDS
        .iter()
        .find(|(word, _)| directive_word(lower_code, word))
        .map(|(_, detail)| *detail)
}

fn directive_word(lower_code: &str, directive: &str) -> bool {
    let bytes = lower_code.as_bytes();
    let needle = directive.as_bytes();
    let mut i = 0;
    while i + needle.len() <= bytes.len() {
        if &bytes[i..i + needle.len()] == needle {
            let before_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            let after = i + needle.len();
            let after_ok = after == bytes.len() || !bytes[after].is_ascii_alphanumeric();
            if before_ok && after_ok {
                return true;
            }
        }
        i += 1;
    }
    false
}

enum PathArg {
    Quoted(String),
    Unquoted,
}

fn directive_path(code: &str, directive: &str) -> Option<PathArg> {
    let lower = code.to_ascii_lowercase();
    let idx = lower.find(directive)?;
    let after = idx + directive.len();
    if after < lower.len() && lower.as_bytes()[after].is_ascii_alphanumeric() {
        return None;
    }
    let rest = code[after..].trim();
    let Some(quote) = rest.chars().next() else {
        return Some(PathArg::Unquoted);
    };
    if quote != '"' && quote != '<' {
        return Some(PathArg::Unquoted);
    }
    let end = if quote == '"' { '"' } else { '>' };
    let body = &rest[1..];
    let Some(stop) = body.find(end) else {
        return Some(PathArg::Unquoted);
    };
    Some(PathArg::Quoted(body[..stop].to_string()))
}

/// A bank-0 address in the SA-1 or Super FX window. ca65 folds `$03000`,
/// `12288`, `%0011000000000000`, `12_288`, `$2FFF+1+1`, `$1800<<1`,
/// `$1800*2`, `$6000/2`, `~$CFFF&$FFFF`, `>$013000<<8`, and `'0'<<8` to
/// `lda $3000`. A literal expression uses ca65 precedence, including the
/// byte operators `<`, `>`, and `^` and a character constant. A same-file
/// `.define`, equate, or `.set` built from those literals is folded too, so
/// `base = $2FFF` / `lda base+1` is still `$3000`. A name assigned more than
/// once, or removed with `.undef`, is rejected. `.charmap` applies from that
/// line on. An unknown symbol stops the fold. A `.repeat` index is substituted
/// when the count is a literal up to 4096. A `.macro` or `.mac` argument, and
/// a parenthesized `.define` argument, is substituted from the call, so a
/// literal passed into `.repeat` or an address is still `$3000`.
/// `.ident` of a literal string, `.concat`, or `.sprintf` is the symbol
/// with that name. A `.sprintf` width or precision above 64 is rejected
/// and is not expanded. A comparison, `.and`, `.or`, `.xor`, `&&`, `||`,
/// or `.not` is folded. `.not` is the lowest prefix, then `.or`, `.xor`,
/// and `.and`. An unknown side is not a value. `.hiword` and `.loword`
/// fold. `.defined` and `.def` are 1 after the symbol's line, and a label
/// on that line counts. `.const` is 1 when the operand is a constant.
/// `.sizeof` of an earlier `.byte`, `.byt`, `.word`, `.dbyt`, or `.res`
/// is that many bytes. A struct's size is the sum of its fields. A union's
/// size is the widest field. `.org` changes the offset and not the size.
/// `.tag` uses that size. A field's `.sizeof` is the field's width.
/// `.blank` and `.tcount` fold. `.strlen` is the
/// byte count of one string. `.strat` is the byte at an index, read
/// through the current `.charmap`. `.left`, `.right`, and `.mid` fold
/// when the slice is one constant. `.definedmacro` is 1 after `.endmacro`
/// or `.endmac`, and 0 after `.delmacro`. A `.macro` line in a body is
/// text. `.if`, `.else`, `.elseif`, and `.repeat` decide whether the
/// macro is defined. `.match` compares token types. `.xmatch` also
/// compares values, after `.concat`, `.ident`, or `.left` splices.
/// `.max` and `.min` fold two constants. `.string` is the decimal of a
/// constant, or the spelling of one name. A name with a letter is rejected
/// inside `.xmatch` and `.strat`. `.ismnemonic` and `.ismnem` are 1 when
/// the name is a mnemonic for the CPU selected so far. This ca65 reports
/// `.ismnemonic(adc)` as 0. `.p816` and `.setcpu "65816"` select the 65816
/// set. A macro that changes the CPU is applied as the body is scanned.
/// `.referenced` and `.ref` are 1 after a use of that symbol. A label, the
/// left side of an equate, `.defined`, `.sizeof`, `.ifdef`, and the check
/// itself are not uses. `.ifconst`, `.ifnconst`, `.export`, `.constructor`,
/// `.destructor`, and `.interruptor` are uses. A macro body counts when it
/// is scanned. A dead `.if` or `.repeat` does not.
/// `.asize` and `.isize` are 8 or 16. `.a8`, `.a16`, `.i8`, and `.i16`
/// set them in 65816 mode. `.smart` makes `rep` and `sep` do the same.
/// Bit 5 is the accumulator and bit 4 is the index. A 6502 line reads 8
/// and keeps the 65816 width. An uncertain arm rejects a width it could
/// change.
/// `vmadd = $2116` /
/// `stz vmadd+1` is `$2117`. A `.byte`, `.byt`, `.word`, `.addr`,
/// `.dbyt`, `.faraddr`, `.dword`, or `.res` is read as 65816 code.
/// Leading one-byte opcodes are skipped, and the next instruction is the
/// one that is judged. An absolute or long operand in the window is
/// rejected. A relocatable byte inside that operand is rejected. The
/// instruction may finish on the next data line or `.res`. A later
/// instruction in the same bytes is not read. A long address uses all 24
/// bits. A long address whose bank byte is a concrete non-zero value is
/// outside the window. `$7E3000` is a different bank.
#[cfg(test)]
fn coprocessor_operand(lower_code: &str) -> bool {
    let known = HashMap::new();
    let poison = HashSet::new();
    let defined = HashSet::new();
    let sym = Sym::new();
    let macros = HashSet::new();
    let facts = Facts {
        defined: &defined,
        sym: &sym,
        macros: &macros,
        cpu: Cpu::M6502,
        acc: 8,
        idx: 8,
        uses: None,
        record: false,
        maybe: false,
    };
    let charmap = identity_map();
    coprocessor_parts(lower_code, &known, &poison, &charmap, false, &facts)
}

fn coprocessor_parts(
    lower_code: &str,
    known: &HashMap<String, i64>,
    poison: &HashSet<String>,
    charmap: &[u8; 256],
    charmap_opaque: bool,
    facts: &Facts<'_>,
) -> bool {
    let b = lower_code.as_bytes();
    let mut i = 0;
    let mut covered = 0usize;
    let mut in_string = false;
    let mut hit = false;
    // Inner starts, such as the `$3000` inside `>$3000`, keep the uses from
    // before the outer expression. They must not see a name that expression
    // records after `.referenced`.
    let mut freeze = facts.uses.map(UseSets::snapshot);
    let suppress = macro_call_line(lower_code, facts.macros);
    while i < b.len() {
        if b[i] == b'"' {
            in_string = !in_string;
            i += 1;
            continue;
        }
        if !starts_expr(b, i) {
            i += 1;
            continue;
        }
        if in_string || i < covered {
            let frozen_facts = frozen_facts(facts, freeze.as_ref());
            if expr_span(
                &lower_code[i..],
                known,
                poison,
                charmap,
                charmap_opaque,
                &frozen_facts,
                Notes::quiet(),
            )
            .0
            {
                hit = true;
            }
            i += 1;
            continue;
        }
        if let Some(uses) = facts.uses {
            freeze = Some(uses.snapshot());
        }
        let (note_names, note_unknown) = if suppress {
            (false, false)
        } else {
            ident_note_flags(lower_code, i)
        };
        let (window, consumed) = expr_span(
            &lower_code[i..],
            known,
            poison,
            charmap,
            charmap_opaque,
            facts,
            Notes {
                names: note_names,
                unknown: note_unknown,
            },
        );
        if window {
            hit = true;
        }
        if consumed > 0 {
            covered = i + consumed;
        }
        i += 1;
    }
    hit
}

fn starts_literal(bytes: &[u8], i: usize) -> bool {
    let c = bytes[i];
    if c == b'$' || c == b'%' {
        return true;
    }
    if !c.is_ascii_digit() {
        return false;
    }
    if i == 0 {
        return true;
    }
    let prev = bytes[i - 1];
    !(prev.is_ascii_alphanumeric() || prev == b'_' || prev == b'$' || prev == b'%')
}

fn starts_expr(bytes: &[u8], i: usize) -> bool {
    if starts_literal(bytes, i)
        || bytes[i] == b'~'
        || bytes[i] == b'('
        || bytes[i] == b'^'
        || bytes[i] == b'\''
        || starts_ident(bytes, i)
    {
        return true;
    }
    if bytes[i] == b'<' && !two_char_op(bytes, i) {
        return true;
    }
    if bytes[i] == b'>' && !two_char_op(bytes, i) {
        return true;
    }
    bytes[i] == b'.'
        && (dot_word_at(bytes, i, b"bitnot")
            || dot_word_at(bytes, i, b"lobyte")
            || dot_word_at(bytes, i, b"hibyte")
            || dot_word_at(bytes, i, b"bankbyte")
            || dot_word_at(bytes, i, b"ident")
            || dot_word_at(bytes, i, b"hiword")
            || dot_word_at(bytes, i, b"loword")
            || dot_word_at(bytes, i, b"defined")
            || dot_word_at(bytes, i, b"def")
            || dot_word_at(bytes, i, b"const")
            || dot_word_at(bytes, i, b"sizeof")
            || dot_word_at(bytes, i, b"blank")
            || dot_word_at(bytes, i, b"tcount")
            || dot_word_at(bytes, i, b"definedmacro")
            || dot_word_at(bytes, i, b"strlen")
            || dot_word_at(bytes, i, b"strat")
            || dot_word_at(bytes, i, b"left")
            || dot_word_at(bytes, i, b"right")
            || dot_word_at(bytes, i, b"mid")
            || dot_word_at(bytes, i, b"xmatch")
            || dot_word_at(bytes, i, b"match")
            || dot_word_at(bytes, i, b"max")
            || dot_word_at(bytes, i, b"min")
            || dot_word_at(bytes, i, b"ismnemonic")
            || dot_word_at(bytes, i, b"ismnem")
            || dot_word_at(bytes, i, b"referenced")
            || dot_word_at(bytes, i, b"ref")
            || dot_word_at(bytes, i, b"asize")
            || dot_word_at(bytes, i, b"isize"))
}

fn starts_ident(bytes: &[u8], i: usize) -> bool {
    let c = bytes[i];
    if !(c.is_ascii_alphabetic() || c == b'_') {
        return false;
    }
    if i == 0 {
        return true;
    }
    let prev = bytes[i - 1];
    !(prev.is_ascii_alphanumeric()
        || prev == b'_'
        || prev == b'$'
        || prev == b'%'
        || prev == b'\'')
}

/// `<<`, `>>`, `<=`, `>=`, and `<>` are not the one-byte operators.
fn two_char_op(bytes: &[u8], i: usize) -> bool {
    let Some(second) = bytes.get(i + 1) else {
        return false;
    };
    *second == bytes[i] || *second == b'=' || (bytes[i] == b'<' && *second == b'>')
}

fn dot_word_at(bytes: &[u8], i: usize, name: &[u8]) -> bool {
    if bytes.get(i) != Some(&b'.') {
        return false;
    }
    let start = i + 1;
    let end = start + name.len();
    bytes.get(start..end) == Some(name) && !bytes.get(end).is_some_and(u8::is_ascii_alphabetic)
}

fn in_coprocessor_window(addr: i64) -> bool {
    (0x2200..=0x23FF).contains(&addr) || (0x3000..=0x34FF).contains(&addr)
}

struct Notes {
    names: bool,
    unknown: bool,
}

impl Notes {
    const fn quiet() -> Self {
        Self {
            names: false,
            unknown: false,
        }
    }
}

fn expr_span(
    text: &str,
    known: &HashMap<String, i64>,
    poison: &HashSet<String>,
    charmap: &[u8; 256],
    charmap_opaque: bool,
    facts: &Facts<'_>,
    notes: Notes,
) -> (bool, usize) {
    let mut parser = Parser {
        text,
        at: 0,
        known,
        poison,
        charmap,
        charmap_opaque,
        facts,
        note_names: notes.names,
        note_unknown: notes.unknown,
    };
    let folded = parse_expr(&mut parser, 0);
    let hit = match folded {
        Fold::Flag => true,
        Fold::Value(value) => in_coprocessor_window(value),
        Fold::None => false,
    };
    (hit, parser.at)
}

fn line_mode(in_macro: bool, regions: &Regions) -> (bool, bool) {
    if in_macro || !region_maybe(regions) {
        (false, false)
    } else if region_sure(regions) {
        (true, false)
    } else {
        (true, true)
    }
}

/// `.if`, `.elseif`, and `.repeat` parse the condition again when the region
/// updates. `.ifconst` and `.ifdef` do not. The second parse is the one that
/// records, so the arm matches the left-to-right value.
fn reparsed_condition(line: &str) -> bool {
    let (_, rest) = split_labels(line);
    let line = rest.trim();
    if strip_word(line, ".ifconst").is_some()
        || strip_word(line, ".ifnconst").is_some()
        || strip_word(line, ".ifdef").is_some()
        || strip_word(line, ".ifndef").is_some()
        || strip_word(line, ".ifref").is_some()
        || strip_word(line, ".ifnref").is_some()
        || strip_word(line, ".ifblank").is_some()
        || strip_word(line, ".ifnblank").is_some()
    {
        return false;
    }
    strip_word(line, ".elseif").is_some()
        || strip_word(line, ".if").is_some()
        || strip_word(line, ".repeat").is_some()
}

fn has_ref_func(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut in_string = false;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            in_string = !in_string;
            i += 1;
            continue;
        }
        if !in_string && (dot_word_at(bytes, i, b"referenced") || dot_word_at(bytes, i, b"ref")) {
            return true;
        }
        i += 1;
    }
    false
}

/// A macro argument is not a use. The expanded body is.
fn macro_call_line(line: &str, macros: &HashSet<String>) -> bool {
    if macros.is_empty() {
        return false;
    }
    let (_, rest) = split_labels(line);
    let rest = rest.trim();
    if rest.is_empty() || rest.starts_with('.') || introduced_equate(line).is_some() {
        return false;
    }
    let Some((name, _)) = take_name(rest) else {
        return false;
    };
    macros.contains(&name.to_ascii_lowercase())
}

fn ident_note_flags(line: &str, i: usize) -> (bool, bool) {
    if !starts_ident(line.as_bytes(), i) {
        return (true, false);
    }
    if is_label_at(line, i) || is_lhs_at(line, i) || is_mnemonic_at(line, i) || is_hidden_arg(line, i)
    {
        return (false, false);
    }
    (true, true)
}

fn is_label_at(line: &str, i: usize) -> bool {
    let Some((_, at)) = ident_end(line, i) else {
        return false;
    };
    let bytes = line.as_bytes();
    bytes.get(at) == Some(&b':') && bytes.get(at + 1) != Some(&b':')
}

fn is_lhs_at(line: &str, i: usize) -> bool {
    let Some((_, at)) = ident_end(line, i) else {
        return false;
    };
    let rest = line[at..].trim_start();
    rest.starts_with(":=") || rest.starts_with('=') || strip_word(rest, ".set").is_some()
}

fn is_mnemonic_at(line: &str, i: usize) -> bool {
    mnemonic_index(line) == Some(i)
}

fn mnemonic_index(line: &str) -> Option<usize> {
    let (_, rest) = split_labels(line);
    if rest.is_empty() || rest.starts_with('.') || introduced_equate(line).is_some() {
        return None;
    }
    let offset = line.len().checked_sub(rest.len())?;
    take_name(rest)?;
    Some(offset)
}

fn ident_end(line: &str, i: usize) -> Option<(usize, usize)> {
    let bytes = line.as_bytes();
    if i >= bytes.len() || !(bytes[i].is_ascii_alphabetic() || bytes[i] == b'_') {
        return None;
    }
    let mut n = i + 1;
    while n < bytes.len() && (bytes[n].is_ascii_alphanumeric() || bytes[n] == b'_') {
        n += 1;
    }
    Some((n, skip_ws_at(line, n)))
}

fn skip_ws_at(line: &str, mut i: usize) -> usize {
    let bytes = line.as_bytes();
    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }
    i
}

fn is_hidden_arg(line: &str, i: usize) -> bool {
    let prev = previous_word(line, i);
    const HIDE: &[&str] = &[
        ".ifdef", ".ifndef", ".ifref", ".ifnref", ".global", ".macro", ".mac", ".proc", ".scope",
        ".enum", ".struct", ".union", ".delmacro", ".delmac", ".undef",
    ];
    HIDE.contains(&prev)
}

fn previous_word(line: &str, i: usize) -> &str {
    let bytes = line.as_bytes();
    let mut j = i;
    while j > 0 && (bytes[j - 1] == b' ' || bytes[j - 1] == b'\t') {
        j -= 1;
    }
    let end = j;
    while j > 0 && (bytes[j - 1].is_ascii_alphanumeric() || bytes[j - 1] == b'_' || bytes[j - 1] == b'.')
    {
        j -= 1;
    }
    &line[j..end]
}

fn literal_in_window(
    line: &str,
    known: &HashMap<String, i64>,
    poison: &HashSet<String>,
    charmap: &[u8; 256],
    charmap_opaque: bool,
    facts: &Facts<'_>,
) -> bool {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut in_string = false;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            in_string = !in_string;
            i += 1;
            continue;
        }
        if !in_string && starts_literal(bytes, i) {
            let mut parser = Parser {
                text: &line[i..],
                at: 0,
                known,
                poison,
                charmap,
                charmap_opaque,
                facts,
                note_names: false,
                note_unknown: false,
            };
            match parser.literal() {
                Fold::Flag => return true,
                Fold::Value(value) if in_coprocessor_window(value) => return true,
                _ => {}
            }
        }
        i += 1;
    }
    false
}

fn frozen_facts<'a>(facts: &Facts<'a>, freeze: Option<&'a UseSets>) -> Facts<'a> {
    Facts {
        defined: facts.defined,
        sym: facts.sym,
        macros: facts.macros,
        cpu: facts.cpu,
        acc: facts.acc,
        idx: facts.idx,
        uses: freeze.or(facts.uses),
        record: false,
        maybe: false,
    }
}

fn identity_map() -> [u8; 256] {
    std::array::from_fn(|i| i as u8)
}

enum Fold {
    None,
    Value(i64),
    /// Nested past the depth cap, or a literal that does not fit. Fail closed.
    Flag,
}

enum Bin {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    And,
    Or,
    Xor,
    Shl,
    Shr,
}

enum Logic {
    Or,
    Xor,
    And,
}

enum CmpOp {
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
}

/// Names and sizes ca65 has already passed. A macro name joins `macros`
/// at `.endmacro`, not on the header line.
struct Facts<'a> {
    defined: &'a HashSet<String>,
    /// Label widths, struct sizes, and field offsets seen on earlier lines.
    sym: &'a Sym,
    macros: &'a HashSet<String>,
    /// CPU selected by `.p816`, `.p02`, or `.setcpu` on an earlier line.
    cpu: Cpu,
    /// Saved 65816 accumulator and index widths: 8, 16, or -1 when unknown.
    acc: i64,
    /// A 6502 `.asize` or `.isize` still reads 8. These fields hold the return.
    idx: i64,
    /// Uses so far. None on a fold that does not track `.referenced`.
    uses: Option<&'a UseSets>,
    /// Record identifiers this parse consumes.
    record: bool,
    /// A use in an arm that might not run.
    maybe: bool,
}

/// Symbols used by an earlier operand. `.referenced` reads both sets.
struct UseSets {
    used: RefCell<HashSet<String>>,
    unsure: RefCell<HashSet<String>>,
}

impl UseSets {
    fn new() -> Self {
        Self {
            used: RefCell::new(HashSet::new()),
            unsure: RefCell::new(HashSet::new()),
        }
    }

    fn snapshot(&self) -> Self {
        Self {
            used: RefCell::new(self.used.borrow().clone()),
            unsure: RefCell::new(self.unsure.borrow().clone()),
        }
    }

    fn restore(&self, saved: &UseSets) {
        *self.used.borrow_mut() = saved.used.borrow().clone();
        *self.unsure.borrow_mut() = saved.unsure.borrow().clone();
    }
}

/// ca65 starts in 6502 mode. `.ismnemonic(adc)` is 0 on this build even then.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Cpu {
    M6502,
    M65816,
    /// A CPU directive outside the two tabulated sets. Later checks are rejected.
    Other,
}

/// `.smart` is off until a sure directive turns it on. An uncertain arm
/// makes a later `rep` or `sep` reject the widths it could change.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Smart {
    Off,
    On,
    Unsure,
}

/// Widths saved for the 65816. The active CPU decides what `.asize` reads.
#[derive(Clone, Copy)]
struct Mode {
    cpu: Cpu,
    acc: i64,
    idx: i64,
}

/// Assembler state at the start of a constant pass. A macro body starts
/// at the caller's CPU and widths, then each pass replays from there.
#[derive(Clone, Copy)]
struct Start {
    cpu: Cpu,
    acc: i64,
    idx: i64,
    smart: Smart,
}

impl Start {
    fn stock() -> Self {
        Self {
            cpu: Cpu::M6502,
            acc: 8,
            idx: 8,
            smart: Smart::Off,
        }
    }
}

struct Width {
    acc: Cell<i64>,
    idx: Cell<i64>,
    smart: Cell<Smart>,
}

impl Width {
    fn from_start(start: Start) -> Self {
        Self {
            acc: Cell::new(start.acc),
            idx: Cell::new(start.idx),
            smart: Cell::new(start.smart),
        }
    }

    fn snapshot(&self) -> (i64, i64, Smart) {
        (self.acc.get(), self.idx.get(), self.smart.get())
    }

    fn restore(&self, saved: (i64, i64, Smart)) {
        self.acc.set(saved.0);
        self.idx.set(saved.1);
        self.smart.set(saved.2);
    }
}

fn mode_now(cpu: &Cell<Cpu>, width: &Width) -> Mode {
    Mode {
        cpu: cpu.get(),
        acc: width.acc.get(),
        idx: width.idx.get(),
    }
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
    known: &'a HashMap<String, i64>,
    poison: &'a HashSet<String>,
    charmap: &'a [u8; 256],
    charmap_opaque: bool,
    facts: &'a Facts<'a>,
    /// A known name consumed here is a use. False for a mnemonic, a label,
    /// an equate's left side, or a directive that does not reference.
    note_names: bool,
    /// An unknown operand name is still a use. Forward `lda foo` counts.
    note_unknown: bool,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn skip_ws(&mut self) {
        while let Some(c) = self.rest().chars().next() {
            if c == ' ' || c == '\t' {
                self.at += c.len_utf8();
            } else {
                break;
            }
        }
    }

    fn eat_dot(&mut self, name: &str) -> bool {
        self.skip_ws();
        let rest = self.rest();
        if !rest.starts_with('.') {
            return false;
        }
        let after = &rest[1..];
        if !after.starts_with(name) {
            return false;
        }
        let end = name.len();
        if after
            .as_bytes()
            .get(end)
            .is_some_and(u8::is_ascii_alphabetic)
        {
            return false;
        }
        self.at += 1 + name.len();
        true
    }

    fn literal(&mut self) -> Fold {
        self.skip_ws();
        let bytes = self.rest().as_bytes();
        if bytes.is_empty() {
            return Fold::None;
        }
        if bytes[0] == b'\'' {
            return self.char_literal();
        }
        let radix: i64 = if bytes[0] == b'$' {
            self.at += 1;
            16
        } else if bytes[0] == b'%' {
            self.at += 1;
            2
        } else if bytes[0].is_ascii_digit() {
            10
        } else {
            return Fold::None;
        };
        let bytes = self.rest().as_bytes();
        let mut acc: i64 = 0;
        let mut any_digit = false;
        let mut n = 0;
        while n < bytes.len() {
            let c = bytes[n];
            if c == b'_' {
                n += 1;
                continue;
            }
            let Some(digit) = digit_value(c, radix) else {
                break;
            };
            any_digit = true;
            let Some(next) = acc.checked_mul(radix).and_then(|v| v.checked_add(digit)) else {
                return Fold::Flag;
            };
            acc = next;
            n += 1;
        }
        if !any_digit {
            return Fold::None;
        }
        self.at += n;
        Fold::Value(acc)
    }

    fn char_literal(&mut self) -> Fold {
        let bytes = self.rest().as_bytes();
        if bytes.len() >= 3 && bytes[0] == b'\'' && bytes[1] != b'\'' && bytes[2] == b'\'' {
            self.at += 3;
            if self.charmap_opaque {
                return Fold::Flag;
            }
            // The source byte selects the slot. `.charmap` writes that slot.
            return Fold::Value(i64::from(self.charmap[bytes[1] as usize]));
        }
        Fold::None
    }

    fn known_ident(&mut self) -> Fold {
        self.skip_ws();
        let (name, len, path) = {
            let rest = self.rest();
            let bytes = rest.as_bytes();
            if bytes.is_empty() || !(bytes[0].is_ascii_alphabetic() || bytes[0] == b'_') {
                return Fold::None;
            }
            let mut n = 1;
            while n < bytes.len() && (bytes[n].is_ascii_alphanumeric() || bytes[n] == b'_') {
                n += 1;
            }
            let path = rest[n..].trim_start().starts_with("::");
            (rest[..n].to_string(), n, path)
        };
        // `S::bb` is the field's offset. An equate of the same spelling is not.
        if path {
            self.at += len;
            return self.scoped_offset(&name);
        }
        let record_this = self.note_names && self.facts.record;
        if self.poison.contains(&name) {
            if record_this {
                note_symbol(self.facts, &name);
            }
            self.at += len;
            return Fold::Flag;
        }
        if let Some(value) = self.known.get(&name) {
            if record_this {
                note_symbol(self.facts, &name);
            }
            self.at += len;
            return Fold::Value(*value);
        }
        if let Some(value) = lookup_offset(self.facts.sym, &[name.to_ascii_lowercase()]) {
            self.at += len;
            return if value < 0 {
                Fold::Flag
            } else {
                Fold::Value(value)
            };
        }
        if record_this && self.note_unknown {
            note_symbol(self.facts, &name);
        }
        Fold::None
    }

    /// `Type::field` is that field's offset. The path is absolute.
    /// A missing field is not a value yet. A trailing `::` does not assemble.
    fn scoped_offset(&mut self, first: &str) -> Fold {
        let mut parts = vec![first.to_ascii_lowercase()];
        loop {
            self.skip_ws();
            if !self.rest().starts_with("::") {
                break;
            }
            self.at += 2;
            self.skip_ws();
            let Some((name, _)) = take_name(self.rest()) else {
                return Fold::Flag;
            };
            self.at += name.len();
            parts.push(name.to_ascii_lowercase());
        }
        if parts.len() < 2 {
            return Fold::Flag;
        }
        match lookup_offset(self.facts.sym, &parts) {
            Some(value) if value < 0 => Fold::Flag,
            Some(value) => Fold::Value(value),
            None => Fold::None,
        }
    }
}

fn note_symbol(facts: &Facts<'_>, name: &str) {
    let Some(uses) = facts.uses else {
        return;
    };
    if !facts.record {
        return;
    }
    let key = name.to_ascii_lowercase();
    if facts.maybe {
        uses.unsure.borrow_mut().insert(key);
    } else {
        uses.used.borrow_mut().insert(key);
    }
}

fn digit_value(c: u8, radix: i64) -> Option<i64> {
    let value = match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        b'A'..=b'F' => c - b'A' + 10,
        _ => return None,
    } as i64;
    if value < radix { Some(value) } else { None }
}

fn parse_expr(parser: &mut Parser<'_>, depth: u32) -> Fold {
    if depth > 32 {
        return Fold::Flag;
    }
    // `.not` is a prefix below `.or`. It is not a unary inside a sum:
    // `1 + .not 0` is a syntax error on this ca65.
    if parser.eat_dot("not") {
        return fold_bool_not(parse_expr(parser, depth + 1));
    }
    parse_or(parser, depth)
}

fn parse_or(parser: &mut Parser<'_>, depth: u32) -> Fold {
    let mut left = parse_xor(parser, depth);
    while take_logic(parser, Logic::Or) {
        let right = parse_xor(parser, depth);
        left = fold_logic(left, right, Logic::Or);
    }
    left
}

fn parse_xor(parser: &mut Parser<'_>, depth: u32) -> Fold {
    let mut left = parse_and(parser, depth);
    while take_logic(parser, Logic::Xor) {
        let right = parse_and(parser, depth);
        left = fold_logic(left, right, Logic::Xor);
    }
    left
}

fn parse_and(parser: &mut Parser<'_>, depth: u32) -> Fold {
    let mut left = parse_cmp(parser, depth);
    while take_logic(parser, Logic::And) {
        let right = parse_cmp(parser, depth);
        left = fold_logic(left, right, Logic::And);
    }
    left
}

fn parse_cmp(parser: &mut Parser<'_>, depth: u32) -> Fold {
    let mut left = parse_add(parser, depth);
    while let Some(op) = take_cmp(parser) {
        let right = parse_add(parser, depth);
        left = fold_cmp(left, right, op);
    }
    left
}

fn parse_add(parser: &mut Parser<'_>, depth: u32) -> Fold {
    if depth > 32 {
        return Fold::Flag;
    }
    let mut left = parse_term(parser, depth);
    while let Some(op) = take_expr_op(parser) {
        let right = parse_term(parser, depth);
        left = fold_bin(left, right, op);
    }
    left
}

fn parse_term(parser: &mut Parser<'_>, depth: u32) -> Fold {
    let start = parser.at;
    let mut left = parse_unary(parser, depth);
    if matches!(left, Fold::None) && parser.at == start {
        return Fold::None;
    }
    while let Some(op) = take_term_op(parser) {
        let right = parse_unary(parser, depth);
        left = fold_bin(left, right, op);
    }
    left
}

fn parse_unary(parser: &mut Parser<'_>, depth: u32) -> Fold {
    if depth > 32 {
        return Fold::Flag;
    }
    parser.skip_ws();
    if parser.eat_ascii("~") || parser.eat_dot("bitnot") {
        return fold_not(parse_unary(parser, depth + 1));
    }
    if parser.eat_ascii("+") {
        return parse_unary(parser, depth + 1);
    }
    if parser.eat_ascii("-") {
        return fold_neg(parse_unary(parser, depth + 1));
    }
    // `<<`, `<=`, and `<>` are not the low-byte operator. `>>` and `>=`
    // are not the high-byte operator.
    if !parser.rest().starts_with("<<")
        && !parser.rest().starts_with("<=")
        && !parser.rest().starts_with("<>")
        && (parser.eat_ascii("<") || parser.eat_dot("lobyte"))
    {
        return fold_byte(parse_unary(parser, depth + 1), 0);
    }
    if !parser.rest().starts_with(">>")
        && !parser.rest().starts_with(">=")
        && (parser.eat_ascii(">") || parser.eat_dot("hibyte"))
    {
        return fold_byte(parse_unary(parser, depth + 1), 8);
    }
    if parser.eat_ascii("^") || parser.eat_dot("bankbyte") {
        return fold_byte(parse_unary(parser, depth + 1), 16);
    }
    parse_primary(parser, depth)
}

fn parse_primary(parser: &mut Parser<'_>, depth: u32) -> Fold {
    if depth > 32 {
        return Fold::Flag;
    }
    parser.skip_ws();
    if parser.eat_ascii("(") {
        let inner = parse_expr(parser, depth + 1);
        parser.skip_ws();
        let _ = parser.eat_ascii(")");
        return inner;
    }
    if parser.eat_dot("ident") {
        return ident_symbol(parser, depth);
    }
    if let Some(folded) = named_call(parser, depth) {
        return folded;
    }
    match parser.known_ident() {
        Fold::None => {}
        other => return other,
    }
    parser.literal()
}

enum TextFold {
    /// Exact bytes. A number's decimal form, a quote, or a name with no letter.
    Value(String),
    /// A name the scan has already lowercased. A letter may have been upper.
    Unsure(String),
    Flag,
}

/// `.ident("base")` is the symbol `base`. The scan stores names in lowercase.
fn ident_symbol(parser: &mut Parser<'_>, depth: u32) -> Fold {
    parser.skip_ws();
    if !parser.eat_ascii("(") {
        return Fold::Flag;
    }
    let text = parse_text(parser, depth + 1);
    parser.skip_ws();
    if !parser.eat_ascii(")") {
        return Fold::Flag;
    }
    match text {
        TextFold::Flag => Fold::Flag,
        TextFold::Value(name) | TextFold::Unsure(name) => lookup_name(parser, &name),
    }
}

fn named_call(parser: &mut Parser<'_>, depth: u32) -> Option<Fold> {
    if parser.eat_dot("xmatch") {
        return Some(match_value(parser, depth, true));
    }
    if parser.eat_dot("match") {
        return Some(match_value(parser, depth, false));
    }
    if parser.eat_dot("definedmacro") {
        return Some(defined_macro(parser));
    }
    if parser.eat_dot("strlen") {
        return Some(strlen_value(parser, depth));
    }
    if parser.eat_dot("strat") {
        return Some(strat_value(parser, depth));
    }
    if parser.eat_dot("left") {
        return Some(slice_value(parser, depth, Slice::Left));
    }
    if parser.eat_dot("right") {
        return Some(slice_value(parser, depth, Slice::Right));
    }
    if parser.eat_dot("mid") {
        return Some(slice_value(parser, depth, Slice::Mid));
    }
    if parser.eat_dot("hiword") {
        return Some(fold_word(paren_expr(parser, depth), 16));
    }
    if parser.eat_dot("loword") {
        return Some(fold_word(paren_expr(parser, depth), 0));
    }
    if parser.eat_dot("defined") || parser.eat_dot("def") {
        return Some(defined_value(parser));
    }
    if parser.eat_dot("const") {
        return Some(const_value(parser, depth));
    }
    if parser.eat_dot("sizeof") {
        return Some(sizeof_value(parser));
    }
    if parser.eat_dot("blank") {
        return Some(count_call(parser, true));
    }
    if parser.eat_dot("tcount") {
        return Some(count_call(parser, false));
    }
    if parser.eat_dot("max") {
        return Some(extremum(parser, depth, true));
    }
    if parser.eat_dot("min") {
        return Some(extremum(parser, depth, false));
    }
    if parser.eat_dot("asize") {
        return Some(width_value(parser, true));
    }
    if parser.eat_dot("isize") {
        return Some(width_value(parser, false));
    }
    if parser.eat_dot("ismnemonic") || parser.eat_dot("ismnem") {
        return Some(mnemonic_value(parser));
    }
    // `.referenced` is not `.ref` plus a tail. `eat_dot` keeps that boundary,
    // and the longer name is tried first.
    if parser.eat_dot("referenced") || parser.eat_dot("ref") {
        return Some(referenced_value(parser));
    }
    None
}

/// `.referenced` and `.ref` are 1 when that symbol has already been used.
/// The argument itself is not a use. An unknown arm is rejected.
fn referenced_value(parser: &mut Parser<'_>) -> Fold {
    let Some(name) = paren_ident(parser) else {
        return Fold::Flag;
    };
    let key = name.to_ascii_lowercase();
    let Some(uses) = parser.facts.uses else {
        return Fold::Value(0);
    };
    if uses.used.borrow().contains(&key) {
        return Fold::Value(1);
    }
    if uses.unsure.borrow().contains(&key) {
        return Fold::Flag;
    }
    Fold::Value(0)
}

/// `.ismnemonic` and `.ismnem` are 1 when the name is in the current CPU's
/// table. This ca65 answers 0 for `adc` in both tabulated modes.
fn mnemonic_value(parser: &mut Parser<'_>) -> Fold {
    let Some(name) = paren_ident(parser) else {
        return Fold::Flag;
    };
    let name = name.to_ascii_lowercase();
    let table: &[&str] = match parser.facts.cpu {
        Cpu::Other => return Fold::Flag,
        Cpu::M6502 => MNEM_6502,
        Cpu::M65816 => MNEM_816,
    };
    Fold::Value(i64::from(table.binary_search(&name.as_str()).is_ok()))
}

const MNEM_6502: &[&str] = &[
    "and", "asl", "bcc", "bcs", "beq", "bit", "bmi", "bne", "bpl", "brk", "bvc", "bvs",
    "clc", "cld", "cli", "clv", "cmp", "cpx", "cpy", "dec", "dex", "dey", "eor", "inc",
    "inx", "iny", "jmp", "jsr", "lda", "ldx", "ldy", "lsr", "nop", "ora", "pha", "php",
    "pla", "plp", "rol", "ror", "rti", "rts", "sbc", "sec", "sed", "sei", "sta", "stx",
    "sty", "tax", "tay", "tsx", "txa", "txs", "tya",
];

const MNEM_816: &[&str] = &[
    "and", "asl", "bcc", "bcs", "beq", "bit", "bmi", "bne", "bpl", "bra", "brk", "brl",
    "bvc", "bvs", "clc", "cld", "cli", "clv", "cmp", "cop", "cpx", "cpy", "dec", "dex",
    "dey", "eor", "inc", "inx", "iny", "jml", "jmp", "jsl", "jsr", "lda", "ldx", "ldy",
    "lsr", "mvn", "mvp", "nop", "ora", "pea", "pei", "per", "pha", "phb", "phd", "phk",
    "php", "phx", "phy", "pla", "plb", "pld", "plp", "plx", "ply", "rep", "rol", "ror",
    "rti", "rtl", "rts", "sbc", "sec", "sed", "sei", "sep", "sta", "stp", "stx", "sty",
    "stz", "tas", "tax", "tay", "tcd", "tcs", "tdc", "trb", "tsb", "tsc", "tsx", "txa",
    "txs", "txy", "tya", "tyx", "wai", "wdm", "xba", "xce",
];

/// The CPU this one directive selects. `.p02` does not match `.p02x`.
/// `.setcpu` is tested before `.p02`. Anything outside the two tabulated
/// sets, including `.pushcpu`, rejects later mnemonic checks.
fn cpu_choice(line: &str) -> Option<Cpu> {
    let (_, rest) = split_labels(line);
    let line = rest.trim();
    if strip_word(line, ".p816").is_some() {
        return Some(Cpu::M65816);
    }
    if strip_word(line, ".setcpu").is_some() {
        let rest = strip_word(line, ".setcpu").unwrap_or("").trim();
        return Some(match rest {
            "\"65816\"" => Cpu::M65816,
            "\"6502\"" => Cpu::M6502,
            _ => Cpu::Other,
        });
    }
    if strip_word(line, ".p02").is_some() {
        return Some(Cpu::M6502);
    }
    const OTHER: &[&str] = &[
        ".pushcpu", ".popcpu", ".p02x", ".pc02", ".psc02", ".pwc02", ".pce02", ".p4510",
        ".p45gs02", ".p6280", ".pm740", ".pdtv", ".psweet16",
    ];
    if OTHER.iter().any(|word| strip_word(line, word).is_some()) {
        return Some(Cpu::Other);
    }
    None
}

/// Apply a CPU directive that actually assembles. A macro body is text until
/// the call. A dead `.if` or `.repeat` does not switch. An unknown arm
/// rejects later checks, because either CPU might be selected.
fn sync_cpu(line: &str, cpu: &Cell<Cpu>, in_macro: bool, regions: &Regions) {
    if in_macro || !region_maybe(regions) {
        return;
    }
    let Some(choice) = cpu_choice(line) else {
        return;
    };
    if region_sure(regions) {
        cpu.set(choice);
    } else {
        cpu.set(Cpu::Other);
    }
}

/// `.asize` and `.isize` follow the directive, not the size of an immediate
/// operand. Parentheses are not a call.
fn width_value(parser: &mut Parser<'_>, acc: bool) -> Fold {
    parser.skip_ws();
    if parser.rest().starts_with('(') {
        return Fold::Flag;
    }
    match parser.facts.cpu {
        Cpu::Other => Fold::Flag,
        Cpu::M6502 => Fold::Value(8),
        Cpu::M65816 => {
            let n = if acc { parser.facts.acc } else { parser.facts.idx };
            if n < 0 { Fold::Flag } else { Fold::Value(n) }
        }
    }
}

/// Apply `.a8`, `.a16`, `.i8`, `.i16`, `.smart`, `rep`, and `sep`.
/// `sync_cpu` has already run, so a CPU change on this line is visible.
/// Leaving 65816 mode does not erase the width stored for the return.
fn sync_width(line: &str, cpu: &Cell<Cpu>, width: &Width, in_macro: bool, regions: &Regions) {
    if in_macro || !region_maybe(regions) {
        return;
    }
    let (_, rest) = split_labels(line);
    let line = rest.trim();
    let sure = region_sure(regions);
    if apply_direct_width(line, cpu, width, sure) {
        return;
    }
    if apply_smart(line, width, sure) {
        return;
    }
    apply_status(line, cpu, width, sure);
}

fn apply_direct_width(line: &str, cpu: &Cell<Cpu>, width: &Width, sure: bool) -> bool {
    let direct: &[(&str, bool, i64)] = &[
        (".a16", true, 16),
        (".a8", true, 8),
        (".i16", false, 16),
        (".i8", false, 8),
    ];
    for (word, acc, value) in direct {
        let Some(rest) = strip_word(line, word) else {
            continue;
        };
        if cpu.get() == Cpu::M65816 {
            let cell = if *acc { &width.acc } else { &width.idx };
            if rest.is_empty() && sure {
                cell.set(*value);
            } else {
                cell.set(-1);
            }
        }
        return true;
    }
    false
}

fn apply_smart(line: &str, width: &Width, sure: bool) -> bool {
    let Some(rest) = strip_word(line, ".smart") else {
        return false;
    };
    let next = match rest {
        "" | "on" | "+" => Some(Smart::On),
        "off" | "-" => Some(Smart::Off),
        _ => None,
    };
    if let Some(bit) = next {
        width.smart.set(if sure { bit } else { Smart::Unsure });
    } else if cpu_is_tracking(width) {
        width.smart.set(Smart::Unsure);
    }
    true
}

fn cpu_is_tracking(width: &Width) -> bool {
    width.smart.get() != Smart::Off
}

fn apply_status(line: &str, cpu: &Cell<Cpu>, width: &Width, sure: bool) {
    if width.smart.get() == Smart::Off || cpu.get() != Cpu::M65816 {
        return;
    }
    let Some((sep, imm)) = status_imm(line) else {
        return;
    };
    let parsed = imm_value(imm);
    let track = sure && width.smart.get() == Smart::On;
    match parsed {
        Some(value) if (0..=255).contains(&value) && track => set_status_bits(width, value, sep),
        Some(value) if (0..=255).contains(&value) => poison_status_bits(width, value),
        _ => {
            width.acc.set(-1);
            width.idx.set(-1);
        }
    }
}

fn status_imm(line: &str) -> Option<(bool, &str)> {
    let (sep, rest) = if let Some(rest) = strip_word(line, "sep") {
        (true, rest)
    } else {
        (false, strip_word(line, "rep")?)
    };
    rest.trim_start().strip_prefix('#').map(|imm| (sep, imm))
}

fn set_status_bits(width: &Width, value: i64, sep: bool) {
    let bits = value as u8;
    if bits & 0x20 != 0 {
        width.acc.set(if sep { 8 } else { 16 });
    }
    if bits & 0x10 != 0 {
        width.idx.set(if sep { 8 } else { 16 });
    }
}

fn poison_status_bits(width: &Width, value: i64) {
    let bits = value as u8;
    if bits & 0x20 != 0 {
        width.acc.set(-1);
    }
    if bits & 0x10 != 0 {
        width.idx.set(-1);
    }
}

fn imm_value(text: &str) -> Option<i64> {
    let text = text.trim();
    if text.is_empty() || text.chars().any(|c| c.is_ascii_alphabetic() || c == '"') {
        return None;
    }
    if let Some(n) = plain_int(text) {
        return Some(n);
    }
    if text.contains(['+', '-', '<', '>', '~', '(', '*', '/', '|', '&', '^']) {
        return pure_expr(text);
    }
    None
}

fn plain_int(text: &str) -> Option<i64> {
    if let Some(hex) = text.strip_prefix('$') {
        if !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return i64::from_str_radix(hex, 16).ok();
        }
        return None;
    }
    if !text.is_empty() && text.chars().all(|c| c.is_ascii_digit()) {
        return text.parse().ok();
    }
    None
}

fn pure_expr(text: &str) -> Option<i64> {
    let known = HashMap::new();
    let poison = HashSet::new();
    let defined = HashSet::new();
    let sym = Sym::new();
    let macros = HashSet::new();
    let facts = Facts {
        defined: &defined,
        sym: &sym,
        macros: &macros,
        cpu: Cpu::M6502,
        acc: 8,
        idx: 8,
        uses: None,
        record: false,
        maybe: false,
    };
    let charmap = identity_map();
    let (value, rest) = eval_rest(text, &known, &poison, &charmap, false, &facts);
    match value {
        Fold::Value(n) if rest.trim().is_empty() => Some(n),
        _ => None,
    }
}

/// Equates corrected after a macro changes the CPU. The file pass already
/// folded straight-line constants. This publishes a sure line again when
/// expansion has selected a different CPU.
struct LiveEq<'a> {
    cpu: Cpu,
    acc: i64,
    idx: i64,
    regions: &'a Regions,
    in_macro: bool,
    defined: &'a HashSet<String>,
    sym: &'a Sym,
    macros: &'a HashSet<String>,
    charmap: &'a [u8; 256],
    opaque: bool,
    known: &'a RefCell<HashMap<String, i64>>,
    poison: &'a RefCell<HashSet<String>>,
    uses: &'a UseSets,
    record: bool,
    maybe: bool,
}

fn apply_line_equate(line: &str, live: &LiveEq<'_>) -> bool {
    if live.in_macro || !region_sure(live.regions) {
        return false;
    }
    let facts = Facts {
        defined: live.defined,
        sym: live.sym,
        macros: live.macros,
        cpu: live.cpu,
        acc: live.acc,
        idx: live.idx,
        uses: Some(live.uses),
        record: live.record,
        maybe: live.maybe,
    };
    let found = {
        let known = live.known.borrow();
        let poison = live.poison.borrow();
        equate_line(
            line,
            &known,
            &poison,
            live.charmap,
            live.opaque,
            &facts,
        )
    };
    let hit = match &found {
        Equate::Bad(_) => true,
        Equate::Set(_, value) => in_coprocessor_window(*value),
        _ => false,
    };
    publish_equate(
        found,
        &mut live.known.borrow_mut(),
        &mut live.poison.borrow_mut(),
    );
    hit
}

fn publish_equate(
    found: Equate,
    known: &mut HashMap<String, i64>,
    poison: &mut HashSet<String>,
) {
    match found {
        Equate::No | Equate::Later => {}
        Equate::Undef(name) | Equate::Bad(name) => {
            known.remove(&name);
            poison.insert(name);
        }
        Equate::Set(name, value) => {
            if !poison.contains(&name) {
                known.insert(name, value);
            }
        }
    }
}

/// `.max` and `.min` take exactly two constants. One side or three arguments
/// does not assemble. An unknown side is not a value.
fn extremum(parser: &mut Parser<'_>, depth: u32, pick_max: bool) -> Fold {
    let Some(parts) = call_parts(parser) else {
        return Fold::Flag;
    };
    if parts.len() != 2 {
        return Fold::Flag;
    }
    let left = eval_piece(parser, parts[0].trim(), depth + 1);
    let right = eval_piece(parser, parts[1].trim(), depth + 1);
    match (left, right) {
        (Fold::Flag, _) | (_, Fold::Flag) => Fold::Flag,
        (Fold::Value(a), Fold::Value(b)) => {
            Fold::Value(if pick_max { a.max(b) } else { a.min(b) })
        }
        _ => Fold::None,
    }
}

fn paren_expr(parser: &mut Parser<'_>, depth: u32) -> Fold {
    if !parser.eat_ascii("(") {
        return Fold::Flag;
    }
    let inner = parse_expr(parser, depth + 1);
    parser.skip_ws();
    if !parser.eat_ascii(")") {
        return Fold::Flag;
    }
    inner
}

fn fold_word(value: Fold, shift: u32) -> Fold {
    match value {
        // ca65 keeps `$ffffffff` positive and `-1` negative. Both fit the
        // low 32 bits, and the word operators read those bits.
        Fold::Value(n) => Fold::Value(i64::from((n as u32 >> shift) & 0xFFFF)),
        other => other,
    }
}

fn defined_value(parser: &mut Parser<'_>) -> Fold {
    let Some(name) = paren_ident(parser) else {
        return Fold::Flag;
    };
    Fold::Value(i64::from(
        parser
            .facts
            .defined
            .contains(&name.to_ascii_lowercase()),
    ))
}

fn sizeof_value(parser: &mut Parser<'_>) -> Fold {
    let Some(inner) = paren_raw(parser) else {
        return Fold::Flag;
    };
    let Some((parts, rest)) = split_path(inner) else {
        return Fold::Flag;
    };
    if !rest.trim().is_empty() {
        return Fold::Flag;
    }
    // A poisoned layout is -1. Publishing 0 would hide a `.tag` of that type.
    match lookup_size(parser.facts.sym, &parts) {
        Some(size) if size < 0 => Fold::Flag,
        Some(size) => Fold::Value(size),
        None => Fold::None,
    }
}

/// `.const` is 1 only when the operand folds completely. A label is 0.
/// An undefined name is an assembler error; 0 does not invent an address.
fn const_value(parser: &mut Parser<'_>, depth: u32) -> Fold {
    if !parser.eat_ascii("(") {
        return Fold::Flag;
    }
    let inner = parse_expr(parser, depth + 1);
    parser.skip_ws();
    if parser.eat_ascii(")") {
        return match inner {
            Fold::Flag => Fold::Flag,
            Fold::Value(_) => Fold::Value(1),
            Fold::None => Fold::Value(0),
        };
    }
    if matches!(inner, Fold::Flag) || !skip_to_paren(parser) {
        return Fold::Flag;
    }
    Fold::Value(0)
}

fn count_call(parser: &mut Parser<'_>, blank: bool) -> Fold {
    let Some(inner) = paren_raw(parser) else {
        return Fold::Flag;
    };
    let Some(count) = count_tokens(inner) else {
        return Fold::Flag;
    };
    if blank {
        Fold::Value(i64::from(count == 0))
    } else {
        Fold::Value(count)
    }
}

fn paren_ident(parser: &mut Parser<'_>) -> Option<String> {
    let inner = paren_raw(parser)?;
    let (name, rest) = take_name(inner.trim())?;
    if rest.trim().is_empty() {
        Some(name)
    } else {
        None
    }
}

fn paren_raw<'a>(parser: &mut Parser<'a>) -> Option<&'a str> {
    parser.skip_ws();
    if !parser.eat_ascii("(") {
        return None;
    }
    let start = parser.at;
    let bytes = parser.text.as_bytes();
    let mut i = start;
    let mut depth = 1i32;
    let mut in_string = false;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'"' {
            in_string = !in_string;
            i += 1;
            continue;
        }
        if !in_string && c == b'(' {
            depth += 1;
        }
        if !in_string && c == b')' {
            depth -= 1;
            if depth == 0 {
                let inner = &parser.text[start..i];
                parser.at = i + 1;
                return Some(inner);
            }
        }
        i += 1;
    }
    None
}

fn skip_to_paren(parser: &mut Parser<'_>) -> bool {
    let bytes = parser.rest().as_bytes();
    let mut depth = 1i32;
    let mut in_string = false;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'"' {
            in_string = !in_string;
            i += 1;
            continue;
        }
        if !in_string && c == b'(' {
            depth += 1;
        }
        if !in_string && c == b')' {
            depth -= 1;
            if depth == 0 {
                parser.at += i + 1;
                return true;
            }
        }
        i += 1;
    }
    false
}

/// ca65 tokens inside `.tcount` and `.blank`. Braces group, so `{}` is empty.
/// A dot word is one token. The result is `None` when a quote is not closed.
fn count_tokens(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut count = 0i64;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b' ' || c == b'\t' || c == b'{' || c == b'}' {
            i += 1;
            continue;
        }
        if c == b'"' {
            i += 1;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            if i >= bytes.len() {
                return None;
            }
            i += 1;
            count += 1;
            continue;
        }
        if c == b'\'' {
            if i + 2 < bytes.len() && bytes[i + 1] != b'\'' && bytes[i + 2] == b'\'' {
                i += 3;
                count += 1;
                continue;
            }
            return None;
        }
        if c == b'.' {
            i += 1;
            if i < bytes.len() && (bytes[i].is_ascii_alphabetic() || bytes[i] == b'_') {
                i += 1;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
            }
            count += 1;
            continue;
        }
        if c == b'$' || c == b'%' || c.is_ascii_digit() {
            let hex = c == b'$';
            let bin = c == b'%';
            if hex || bin {
                i += 1;
            }
            let start = i;
            while i < bytes.len() && (bytes[i] == b'_' || digit_ok(bytes[i], hex, bin)) {
                i += 1;
            }
            if i == start {
                return None;
            }
            count += 1;
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            count += 1;
            continue;
        }
        if i + 1 < bytes.len() {
            let two = &bytes[i..i + 2];
            if two == b"<<"
                || two == b">>"
                || two == b"<="
                || two == b">="
                || two == b"<>"
                || two == b"&&"
                || two == b"||"
            {
                i += 2;
                count += 1;
                continue;
            }
        }
        if c.is_ascii() {
            i += 1;
            count += 1;
            continue;
        }
        return None;
    }
    Some(count)
}

fn digit_ok(c: u8, hex: bool, bin: bool) -> bool {
    if bin {
        return c == b'0' || c == b'1';
    }
    if hex {
        return c.is_ascii_hexdigit();
    }
    c.is_ascii_digit()
}

fn defined_macro(parser: &mut Parser<'_>) -> Fold {
    let Some(name) = paren_ident(parser) else {
        return Fold::Flag;
    };
    Fold::Value(i64::from(
        parser
            .facts
            .macros
            .contains(&name.to_ascii_lowercase()),
    ))
}

/// `.strlen` is the raw byte count. A backslash is a byte, not an escape.
/// `.charmap` does not change the count.
fn strlen_value(parser: &mut Parser<'_>, depth: u32) -> Fold {
    let Some(inner) = paren_raw(parser) else {
        return Fold::Flag;
    };
    let inner = inner.to_string();
    let body = match text_arg(parser, inner.trim(), depth + 1) {
        TextFold::Value(body) | TextFold::Unsure(body) => body,
        TextFold::Flag => return Fold::Flag,
    };
    i64::try_from(body.len()).map(Fold::Value).unwrap_or(Fold::Flag)
}

/// `.strat` is one byte after the current `.charmap`. An index outside the
/// string is not a value. An opaque map can be any byte, so it is rejected.
fn strat_value(parser: &mut Parser<'_>, depth: u32) -> Fold {
    let Some(parts) = call_parts(parser) else {
        return Fold::Flag;
    };
    if parts.len() != 2 {
        return Fold::Flag;
    }
    let (body, unsure) = match text_arg(parser, parts[0].trim(), depth + 1) {
        TextFold::Value(body) => (body, false),
        TextFold::Unsure(body) => (body, true),
        TextFold::Flag => return Fold::Flag,
    };
    let index = eval_piece(parser, parts[1].trim(), depth + 1);
    let Fold::Value(index) = index else {
        return index;
    };
    let Ok(index) = usize::try_from(index) else {
        return Fold::None;
    };
    let Some(byte) = body.as_bytes().get(index).copied() else {
        return Fold::None;
    };
    // The stored name is lowercase. An upper letter is 32 below and can
    // leave the window while the lower letter stays in, or the reverse.
    if unsure && byte.is_ascii_alphabetic() {
        return Fold::Flag;
    }
    if parser.charmap_opaque {
        return Fold::Flag;
    }
    Fold::Value(i64::from(parser.charmap[byte as usize]))
}

/// One string expression: a quote, `.concat`, `.sprintf`, or `.string`.
fn text_arg(parser: &Parser<'_>, text: &str, depth: u32) -> TextFold {
    let mut child = Parser {
        text,
        at: 0,
        known: parser.known,
        poison: parser.poison,
        charmap: parser.charmap,
        charmap_opaque: parser.charmap_opaque,
        facts: parser.facts,
        note_names: parser.note_names,
        note_unknown: parser.note_unknown,
    };
    let value = parse_text(&mut child, depth);
    child.skip_ws();
    if !child.rest().is_empty() {
        return TextFold::Flag;
    }
    value
}

enum Slice {
    Left,
    Right,
    Mid,
}

/// `.left`, `.right`, and `.mid` splice tokens, then the splice is an expression.
/// An empty splice is a syntax error on this ca65.
fn slice_value(parser: &mut Parser<'_>, depth: u32, kind: Slice) -> Fold {
    match slice_source(parser, depth, kind) {
        Ok(text) => eval_piece(parser, &text, depth + 1),
        Err(fold) => fold,
    }
}

fn slice_source(parser: &mut Parser<'_>, depth: u32, kind: Slice) -> Result<String, Fold> {
    let Some(parts) = call_parts(parser) else {
        return Err(Fold::Flag);
    };
    let (start_text, count_text, list) = match kind {
        Slice::Mid => {
            if parts.len() != 3 {
                return Err(Fold::Flag);
            }
            (Some(parts[0].trim().to_string()), parts[1].trim().to_string(), parts[2].clone())
        }
        Slice::Left | Slice::Right => {
            if parts.len() != 2 {
                return Err(Fold::Flag);
            }
            (None, parts[0].trim().to_string(), parts[1].clone())
        }
    };
    let list = unwrap_braces(&list).to_string();
    let Some(tokens) = tokens_of(&list) else {
        return Err(Fold::Flag);
    };
    let count = match eval_piece(parser, &count_text, depth + 1) {
        Fold::Value(n) => n,
        other => return Err(other),
    };
    let start = if let Some(text) = start_text {
        match eval_piece(parser, &text, depth + 1) {
            Fold::Value(n) => n,
            other => return Err(other),
        }
    } else if matches!(kind, Slice::Right) {
        let len = tokens.len() as i64;
        if count >= len { 0 } else { len - count }
    } else {
        0
    };
    let Some(text) = slice_tokens(&tokens, start, count) else {
        return Err(Fold::Flag);
    };
    Ok(text)
}

fn call_parts(parser: &mut Parser<'_>) -> Option<Vec<String>> {
    let inner = paren_raw(parser)?;
    split_commas(inner).map(|parts| parts.into_iter().map(str::to_string).collect())
}

fn unwrap_braces(text: &str) -> &str {
    let text = text.trim();
    let bytes = text.as_bytes();
    if bytes.first() != Some(&b'{') || bytes.last() != Some(&b'}') {
        return text;
    }
    let mut depth = 0i32;
    let mut in_string = false;
    for (i, c) in bytes.iter().enumerate() {
        if *c == b'"' {
            in_string = !in_string;
            continue;
        }
        if in_string {
            continue;
        }
        if *c == b'{' {
            depth += 1;
        } else if *c == b'}' {
            depth -= 1;
            if depth == 0 {
                if i + 1 == bytes.len() {
                    return text[1..text.len() - 1].trim();
                }
                return text;
            }
        }
    }
    text
}

fn split_commas(text: &str) -> Option<Vec<&str>> {
    let bytes = text.as_bytes();
    let mut items = Vec::new();
    let mut start = 0;
    let mut i = 0;
    let mut paren = 0i32;
    let mut brace = 0i32;
    let mut in_string = false;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'"' {
            in_string = !in_string;
        } else if !in_string && c == b'(' {
            paren += 1;
        } else if !in_string && c == b')' {
            paren -= 1;
            if paren < 0 {
                return None;
            }
        } else if !in_string && c == b'{' {
            brace += 1;
        } else if !in_string && c == b'}' {
            brace -= 1;
            if brace < 0 {
                return None;
            }
        } else if !in_string && paren == 0 && brace == 0 && c == b',' {
            items.push(&text[start..i]);
            start = i + 1;
        }
        i += 1;
    }
    if in_string || paren != 0 || brace != 0 {
        return None;
    }
    items.push(&text[start..]);
    Some(items)
}

fn tokens_of(text: &str) -> Option<Vec<&str>> {
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < bytes.len() {
        let c = bytes[i];
        if c == b' ' || c == b'\t' || c == b'{' || c == b'}' {
            i += 1;
            continue;
        }
        let start = i;
        if c == b'"' {
            i += 1;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            if i >= bytes.len() {
                return None;
            }
            i += 1;
        } else if c == b'\'' {
            if i + 2 < bytes.len() && bytes[i + 1] != b'\'' && bytes[i + 2] == b'\'' {
                i += 3;
            } else {
                return None;
            }
        } else if c == b'.' {
            i += 1;
            if i < bytes.len() && (bytes[i].is_ascii_alphabetic() || bytes[i] == b'_') {
                i += 1;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
            }
        } else if c == b'$' || c == b'%' || c.is_ascii_digit() {
            let hex = c == b'$';
            let bin = c == b'%';
            if hex || bin {
                i += 1;
            }
            let digits = i;
            while i < bytes.len() && (bytes[i] == b'_' || digit_ok(bytes[i], hex, bin)) {
                i += 1;
            }
            if i == digits {
                return None;
            }
        } else if c.is_ascii_alphabetic() || c == b'_' {
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
        } else if i + 1 < bytes.len() {
            let two = &bytes[i..i + 2];
            if two == b"<<"
                || two == b">>"
                || two == b"<="
                || two == b">="
                || two == b"<>"
                || two == b"&&"
                || two == b"||"
            {
                i += 2;
            } else if c.is_ascii() {
                i += 1;
            } else {
                return None;
            }
        } else if c.is_ascii() {
            i += 1;
        } else {
            return None;
        }
        out.push(&text[start..i]);
    }
    Some(out)
}

fn slice_tokens(tokens: &[&str], start: i64, count: i64) -> Option<String> {
    if start < 0 || count <= 0 {
        return None;
    }
    let start = usize::try_from(start).ok()?;
    if start >= tokens.len() {
        return None;
    }
    let count = usize::try_from(count).unwrap_or(usize::MAX);
    let end = start.saturating_add(count).min(tokens.len());
    if end == start {
        return None;
    }
    Some(tokens[start..end].concat())
}

fn eval_piece(parser: &Parser<'_>, text: &str, depth: u32) -> Fold {
    let mut child = Parser {
        text,
        at: 0,
        known: parser.known,
        poison: parser.poison,
        charmap: parser.charmap,
        charmap_opaque: parser.charmap_opaque,
        facts: parser.facts,
        note_names: parser.note_names,
        note_unknown: parser.note_unknown,
    };
    let value = parse_expr(&mut child, depth);
    child.skip_ws();
    if !child.rest().is_empty() {
        return Fold::Flag;
    }
    value
}

/// `.match` compares token types. `.xmatch` also compares token values.
/// A number matches any number for `.match`. `$10` and `16` match for `.xmatch`.
/// `.concat`, `.sprintf`, `.ident`, `.left`, `.right`, and `.mid` splice first.
/// `.strlen` and `.hiword` stay as written.
fn match_value(parser: &mut Parser<'_>, depth: u32, exact: bool) -> Fold {
    let Some(parts) = call_parts(parser) else {
        return Fold::Flag;
    };
    if parts.len() < 2 {
        return Fold::Flag;
    }
    if parts.len() > 2 {
        return Fold::Value(0);
    }
    let Ok(left) = tok_stream(parser, unwrap_braces(parts[0].trim()), depth + 1) else {
        return Fold::Flag;
    };
    let Ok(right) = tok_stream(parser, unwrap_braces(parts[1].trim()), depth + 1) else {
        return Fold::Flag;
    };
    Fold::Value(i64::from(toks_eq(&left, &right, exact)))
}

#[derive(Clone)]
enum Tok {
    Num(i64),
    Str(String),
    Char(u8),
    Ident(String),
    Mark(String),
}

fn toks_eq(left: &[Tok], right: &[Tok], exact: bool) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.iter().zip(right.iter()).all(|(a, b)| tok_eq(a, b, exact))
}

fn tok_eq(left: &Tok, right: &Tok, exact: bool) -> bool {
    match (left, right) {
        (Tok::Num(a), Tok::Num(b)) => !exact || a == b,
        (Tok::Str(a), Tok::Str(b)) => !exact || a == b,
        (Tok::Char(a), Tok::Char(b)) => !exact || a == b,
        (Tok::Ident(a), Tok::Ident(b)) => !exact || a == b,
        (Tok::Mark(a), Tok::Mark(b)) => a == b,
        _ => false,
    }
}

fn tok_stream(parser: &Parser<'_>, text: &str, depth: u32) -> Result<Vec<Tok>, ()> {
    if depth > 32 {
        return Err(());
    }
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b' ' || c == b'\t' || c == b'{' || c == b'}' {
            i += 1;
            continue;
        }
        if c == b'.' {
            let word_end = dot_word_end(bytes, i);
            let word = &text[i + 1..word_end];
            let mut j = word_end;
            while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
                j += 1;
            }
            if is_spliced(word) && bytes.get(j) == Some(&b'(') {
                let Some(end) = close_paren(bytes, j) else {
                    return Err(());
                };
                let call = &text[i..=end];
                out.extend(splice_call(parser, call, depth + 1)?);
                i = end + 1;
                continue;
            }
            if word_end == i + 1 && word.is_empty() {
                out.push(Tok::Mark(".".to_string()));
            } else {
                out.push(Tok::Mark(format!(".{word}")));
            }
            i = word_end;
            continue;
        }
        if c == b'"' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] != b'"' {
                j += 1;
            }
            if j >= bytes.len() {
                return Err(());
            }
            out.push(Tok::Str(text[i + 1..j].to_string()));
            i = j + 1;
            continue;
        }
        if c == b'\'' {
            if i + 2 < bytes.len() && bytes[i + 1] != b'\'' && bytes[i + 2] == b'\'' {
                out.push(Tok::Char(bytes[i + 1]));
                i += 3;
                continue;
            }
            return Err(());
        }
        if c == b'$' || c == b'%' || c.is_ascii_digit() {
            let Some((value, next)) = take_token_number(bytes, i) else {
                return Err(());
            };
            out.push(Tok::Num(value));
            i = next;
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            let mut j = i + 1;
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                j += 1;
            }
            out.push(Tok::Ident(text[i..j].to_ascii_lowercase()));
            i = j;
            continue;
        }
        if i + 1 < bytes.len() {
            let two = &text[i..i + 2];
            if two == "<<" || two == ">>" || two == "<=" || two == ">=" || two == "<>" || two == "&&" || two == "||" {
                out.push(Tok::Mark(two.to_string()));
                i += 2;
                continue;
            }
        }
        if c.is_ascii() {
            out.push(Tok::Mark(text[i..i + 1].to_string()));
            i += 1;
            continue;
        }
        return Err(());
    }
    Ok(out)
}

fn is_spliced(word: &str) -> bool {
    matches!(
        word,
        "concat" | "sprintf" | "string" | "ident" | "left" | "right" | "mid"
    )
}

fn dot_word_end(bytes: &[u8], i: usize) -> usize {
    let mut j = i + 1;
    if j < bytes.len() && (bytes[j].is_ascii_alphabetic() || bytes[j] == b'_') {
        j += 1;
        while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
            j += 1;
        }
    }
    j
}

fn close_paren(bytes: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut in_string = false;
    let mut i = open;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'"' {
            in_string = !in_string;
        } else if !in_string && c == b'(' {
            depth += 1;
        } else if !in_string && c == b')' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn take_token_number(bytes: &[u8], i: usize) -> Option<(i64, usize)> {
    let c = bytes[i];
    let (radix, mut j) = if c == b'$' {
        (16i64, i + 1)
    } else if c == b'%' {
        (2, i + 1)
    } else if c.is_ascii_digit() {
        (10, i)
    } else {
        return None;
    };
    let mut acc = 0i64;
    let mut any = false;
    while j < bytes.len() {
        let Some(digit) = digit_value(bytes[j], radix) else {
            break;
        };
        any = true;
        acc = acc.checked_mul(radix)?.checked_add(digit)?;
        j += 1;
    }
    if !any {
        return None;
    }
    Some((acc, j))
}

fn splice_call(parser: &Parser<'_>, call: &str, depth: u32) -> Result<Vec<Tok>, ()> {
    let mut child = child_parser(parser, call);
    if child.eat_dot("concat") || child.eat_dot("sprintf") || child.eat_dot("string") {
        let TextFold::Value(text) = text_arg(parser, call, depth) else {
            return Err(());
        };
        return Ok(vec![Tok::Str(text)]);
    }
    if child.eat_dot("ident") {
        if !child.eat_ascii("(") {
            return Err(());
        }
        let name = match parse_text(&mut child, depth) {
            TextFold::Value(name) | TextFold::Unsure(name) => name,
            TextFold::Flag => return Err(()),
        };
        child.skip_ws();
        if !child.eat_ascii(")") || !child.rest().trim().is_empty() {
            return Err(());
        }
        if !valid_ident(&name) {
            return Err(());
        }
        return Ok(vec![Tok::Ident(name.to_ascii_lowercase())]);
    }
    let kind = if child.eat_dot("left") {
        Slice::Left
    } else if child.eat_dot("right") {
        Slice::Right
    } else if child.eat_dot("mid") {
        Slice::Mid
    } else {
        return Err(());
    };
    let Ok(text) = slice_source(&mut child, depth, kind) else {
        return Err(());
    };
    tok_stream(parser, &text, depth)
}

fn valid_ident(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || !(bytes[0].is_ascii_alphabetic() || bytes[0] == b'_') {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

fn child_parser<'a>(parser: &'a Parser<'a>, text: &'a str) -> Parser<'a> {
    Parser {
        text,
        at: 0,
        known: parser.known,
        poison: parser.poison,
        charmap: parser.charmap,
        charmap_opaque: parser.charmap_opaque,
        facts: parser.facts,
        note_names: parser.note_names,
        note_unknown: parser.note_unknown,
    }
}

fn lookup_name(parser: &Parser<'_>, name: &str) -> Fold {
    let key = name.to_ascii_lowercase();
    let record_this = parser.note_names && parser.facts.record;
    if parser.poison.contains(&key) {
        if record_this {
            note_symbol(parser.facts, &key);
        }
        return Fold::Flag;
    }
    if let Some(value) = parser.known.get(&key) {
        if record_this {
            note_symbol(parser.facts, &key);
        }
        return Fold::Value(*value);
    }
    // `.ident("foo")` is a use of `foo`, including before the label.
    if record_this {
        note_symbol(parser.facts, &key);
    }
    Fold::None
}

fn parse_text(parser: &mut Parser<'_>, depth: u32) -> TextFold {
    if depth > 32 {
        return TextFold::Flag;
    }
    parser.skip_ws();
    if parser.rest().starts_with('"') {
        return parse_quoted(parser);
    }
    if parser.eat_dot("concat") {
        return parse_concat(parser, depth);
    }
    if parser.eat_dot("sprintf") {
        return parse_sprintf(parser, depth);
    }
    if parser.eat_dot("string") {
        return parse_string_fn(parser, depth);
    }
    TextFold::Flag
}

/// `.string` of a bare name is that spelling, even when the name has a value.
/// Anything else that is a constant is its decimal digits. `.string(foo+0)`
/// does not assemble: a leading name is not an expression.
fn parse_string_fn(parser: &mut Parser<'_>, depth: u32) -> TextFold {
    if depth > 32 {
        return TextFold::Flag;
    }
    parser.skip_ws();
    if !parser.eat_ascii("(") {
        return TextFold::Flag;
    }
    parser.skip_ws();
    let save = parser.at;
    if let Some(name) = take_plain_ident(parser) {
        parser.skip_ws();
        if parser.eat_ascii(")") {
            return ident_text(&name);
        }
        parser.at = save;
        return TextFold::Flag;
    }
    let value = parse_expr(parser, depth + 1);
    parser.skip_ws();
    if !parser.eat_ascii(")") {
        return TextFold::Flag;
    }
    match value {
        Fold::Value(n) => TextFold::Value(n.to_string()),
        Fold::Flag | Fold::None => TextFold::Flag,
    }
}

fn take_plain_ident(parser: &mut Parser<'_>) -> Option<String> {
    let rest = parser.rest();
    let bytes = rest.as_bytes();
    if bytes.is_empty() || !(bytes[0].is_ascii_alphabetic() || bytes[0] == b'_') {
        return None;
    }
    let mut n = 1;
    while n < bytes.len() && (bytes[n].is_ascii_alphanumeric() || bytes[n] == b'_') {
        n += 1;
    }
    let name = rest[..n].to_string();
    parser.at += n;
    Some(name)
}

fn ident_text(name: &str) -> TextFold {
    if name.bytes().any(|c| c.is_ascii_alphabetic()) {
        TextFold::Unsure(name.to_string())
    } else {
        TextFold::Value(name.to_string())
    }
}

fn parse_quoted(parser: &mut Parser<'_>) -> TextFold {
    let rest = parser.rest();
    let bytes = rest.as_bytes();
    if bytes.first() != Some(&b'"') {
        return TextFold::Flag;
    }
    let mut out = String::new();
    let mut i = 1;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            parser.at += i + 1;
            return TextFold::Value(out);
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    TextFold::Flag
}

fn parse_concat(parser: &mut Parser<'_>, depth: u32) -> TextFold {
    parser.skip_ws();
    if !parser.eat_ascii("(") {
        return TextFold::Flag;
    }
    let mut joined = String::new();
    let mut unsure = false;
    loop {
        match parse_text(parser, depth + 1) {
            TextFold::Value(part) => joined.push_str(&part),
            TextFold::Unsure(part) => {
                unsure = true;
                joined.push_str(&part);
            }
            TextFold::Flag => return TextFold::Flag,
        }
        parser.skip_ws();
        if parser.eat_ascii(",") {
            continue;
        }
        break;
    }
    parser.skip_ws();
    if !parser.eat_ascii(")") {
        return TextFold::Flag;
    }
    if unsure {
        TextFold::Unsure(joined)
    } else {
        TextFold::Value(joined)
    }
}

struct NumSpec {
    zero: bool,
    alt: bool,
    width: Option<usize>,
    prec: Option<usize>,
    conv: u8,
}

enum Piece {
    Lit(String),
    Arg(NumSpec),
}

/// ca65 accepts a much wider field. The scan refuses it so a short source
/// line cannot force a multi-megabyte name.
const SPRINTF_FIELD_CAP: usize = 64;

fn parse_sprintf(parser: &mut Parser<'_>, depth: u32) -> TextFold {
    parser.skip_ws();
    if !parser.eat_ascii("(") {
        return TextFold::Flag;
    }
    let TextFold::Value(fmt) = parse_text(parser, depth + 1) else {
        return TextFold::Flag;
    };
    let Some(pieces) = sprintf_pieces(&fmt) else {
        return TextFold::Flag;
    };
    let mut out = String::new();
    let mut unsure = false;
    for piece in pieces {
        match piece {
            Piece::Lit(text) => out.push_str(&text),
            Piece::Arg(spec) => {
                parser.skip_ws();
                if !parser.eat_ascii(",") {
                    return TextFold::Flag;
                }
                match sprintf_arg(parser, depth, &spec) {
                    TextFold::Value(rendered) => out.push_str(&rendered),
                    TextFold::Unsure(rendered) => {
                        unsure = true;
                        out.push_str(&rendered);
                    }
                    TextFold::Flag => return TextFold::Flag,
                }
            }
        }
    }
    parser.skip_ws();
    if parser.rest().starts_with(',') || !parser.eat_ascii(")") {
        return TextFold::Flag;
    }
    if unsure {
        TextFold::Unsure(out)
    } else {
        TextFold::Value(out)
    }
}

fn sprintf_arg(parser: &mut Parser<'_>, depth: u32, spec: &NumSpec) -> TextFold {
    if spec.conv == b's' {
        return parse_text(parser, depth + 1);
    }
    let value = parse_expr(parser, depth + 1);
    parser.skip_ws();
    let rest = parser.rest();
    if !rest.is_empty() && !rest.starts_with(',') && !rest.starts_with(')') {
        return TextFold::Flag;
    }
    let Fold::Value(value) = value else {
        return TextFold::Flag;
    };
    match render_int(value, spec) {
        Some(text) => TextFold::Value(text),
        None => TextFold::Flag,
    }
}

fn sprintf_pieces(fmt: &str) -> Option<Vec<Piece>> {
    let bytes = fmt.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    let mut lit = String::new();
    while i < bytes.len() {
        if bytes[i] != b'%' {
            lit.push(bytes[i] as char);
            i += 1;
            continue;
        }
        if !lit.is_empty() {
            out.push(Piece::Lit(std::mem::take(&mut lit)));
        }
        i += 1;
        if i >= bytes.len() {
            return None;
        }
        if bytes[i] == b'%' {
            out.push(Piece::Lit("%".into()));
            i += 1;
            continue;
        }
        let mut zero = false;
        let mut alt = false;
        while i < bytes.len() && matches!(bytes[i], b'0' | b'#' | b'-' | b'+' | b' ') {
            match bytes[i] {
                b'0' => zero = true,
                b'#' => alt = true,
                _ => return None,
            }
            i += 1;
        }
        let width = take_field(bytes, &mut i)?;
        let prec = if i < bytes.len() && bytes[i] == b'.' {
            i += 1;
            Some(take_field(bytes, &mut i)??)
        } else {
            None
        };
        if i >= bytes.len() {
            return None;
        }
        let conv = bytes[i];
        i += 1;
        if !matches!(conv, b'd' | b'i' | b'u' | b'x' | b'X' | b's' | b'c') {
            return None;
        }
        if conv == b's' && (zero || alt || width.is_some() || prec.is_some()) {
            return None;
        }
        out.push(Piece::Arg(NumSpec {
            zero,
            alt,
            width,
            prec,
            conv,
        }));
    }
    if !lit.is_empty() {
        out.push(Piece::Lit(lit));
    }
    Some(out)
}

/// `None` means the format is rejected. `Some(None)` means this field was absent.
fn take_field(bytes: &[u8], i: &mut usize) -> Option<Option<usize>> {
    if *i >= bytes.len() || !bytes[*i].is_ascii_digit() {
        return Some(None);
    }
    let value = take_uint(bytes, i)?;
    if value > SPRINTF_FIELD_CAP {
        return None;
    }
    Some(Some(value))
}

fn take_uint(bytes: &[u8], i: &mut usize) -> Option<usize> {
    if *i >= bytes.len() || !bytes[*i].is_ascii_digit() {
        return None;
    }
    let mut value: usize = 0;
    while *i < bytes.len() && bytes[*i].is_ascii_digit() {
        value = value.checked_mul(10)?.checked_add((bytes[*i] - b'0') as usize)?;
        *i += 1;
    }
    Some(value)
}

fn render_int(value: i64, spec: &NumSpec) -> Option<String> {
    if spec.width.is_some_and(|w| w > SPRINTF_FIELD_CAP)
        || spec.prec.is_some_and(|p| p > SPRINTF_FIELD_CAP)
    {
        return None;
    }
    if spec.conv == b'c' {
        if spec.zero || spec.alt || spec.width.is_some() || spec.prec.is_some() {
            return None;
        }
        let byte = u8::try_from(value).ok()?;
        return Some(char::from(byte).to_string());
    }
    if value < 0 && (spec.zero || spec.prec.is_some() || matches!(spec.conv, b'u' | b'x' | b'X')) {
        return None;
    }
    if spec.width.is_some() && spec.prec.is_some() {
        return None;
    }
    let (prefix, digits) = match spec.conv {
        b'd' | b'i' => {
            if spec.alt {
                return None;
            }
            if value < 0 {
                ("-".to_string(), value.unsigned_abs().to_string())
            } else {
                (String::new(), value.to_string())
            }
        }
        b'u' => {
            if spec.alt {
                return None;
            }
            (String::new(), value.to_string())
        }
        b'x' | b'X' => {
            let mut digits = format!("{value:x}");
            if spec.conv == b'X' {
                digits.make_ascii_uppercase();
            }
            let prefix = if spec.alt {
                if spec.conv == b'X' { "0X" } else { "0x" }
            } else {
                ""
            };
            (prefix.to_string(), digits)
        }
        _ => return None,
    };
    let digits = match spec.prec {
        Some(prec) if digits.len() < prec => format!("{digits:0>prec$}"),
        _ => digits,
    };
    let mut field = format!("{prefix}{digits}");
    if let Some(width) = spec.width
        && field.len() < width
    {
        let pad = width - field.len();
        if spec.zero && spec.alt && !prefix.is_empty() {
            return None;
        }
        field = if spec.zero {
            format!("{prefix}{:0>pad$}{digits}", "")
        } else {
            format!("{field:>width$}")
        };
    }
    Some(field)
}

impl<'a> Parser<'a> {
    fn eat_ascii(&mut self, token: &str) -> bool {
        self.skip_ws();
        if self.rest().starts_with(token) {
            self.at += token.len();
            true
        } else {
            false
        }
    }
}

fn take_logic(parser: &mut Parser<'_>, op: Logic) -> bool {
    parser.skip_ws();
    match op {
        Logic::Or => {
            if parser.rest().starts_with("||") {
                parser.at += 2;
                return true;
            }
            parser.eat_dot("or")
        }
        Logic::Xor => parser.eat_dot("xor"),
        Logic::And => {
            if parser.rest().starts_with("&&") {
                parser.at += 2;
                return true;
            }
            parser.eat_dot("and")
        }
    }
}

fn take_cmp(parser: &mut Parser<'_>) -> Option<CmpOp> {
    parser.skip_ws();
    let rest = parser.rest();
    let (n, op) = if rest.starts_with("<>") {
        (2, CmpOp::Ne)
    } else if rest.starts_with("<=") {
        (2, CmpOp::Le)
    } else if rest.starts_with(">=") {
        (2, CmpOp::Ge)
    } else if rest.starts_with("<<") || rest.starts_with(">>") {
        return None;
    } else if rest.starts_with('=') {
        (1, CmpOp::Eq)
    } else if rest.starts_with('<') {
        (1, CmpOp::Lt)
    } else if rest.starts_with('>') {
        (1, CmpOp::Gt)
    } else {
        return None;
    };
    parser.at += n;
    Some(op)
}

fn fold_logic(left: Fold, right: Fold, op: Logic) -> Fold {
    match (left, right) {
        (Fold::Flag, _) | (_, Fold::Flag) => Fold::Flag,
        (Fold::Value(a), Fold::Value(b)) => {
            let bit = match op {
                Logic::And => a != 0 && b != 0,
                Logic::Or => a != 0 || b != 0,
                Logic::Xor => (a != 0) != (b != 0),
            };
            Fold::Value(i64::from(bit))
        }
        // An unknown symbol is not a value. Keeping the other side would
        // invent an address ca65 does not assemble.
        _ => Fold::None,
    }
}

fn fold_cmp(left: Fold, right: Fold, op: CmpOp) -> Fold {
    match (left, right) {
        (Fold::Flag, _) | (_, Fold::Flag) => Fold::Flag,
        (Fold::Value(a), Fold::Value(b)) => {
            // ca65 compares the wide value. `$ffffffff` stays positive.
            // Unary `-1` is negative, so `-1 < 1` is true.
            let bit = match op {
                CmpOp::Eq => a == b,
                CmpOp::Ne => a != b,
                CmpOp::Lt => a < b,
                CmpOp::Gt => a > b,
                CmpOp::Le => a <= b,
                CmpOp::Ge => a >= b,
            };
            Fold::Value(i64::from(bit))
        }
        _ => Fold::None,
    }
}

fn fold_bool_not(value: Fold) -> Fold {
    match value {
        Fold::Value(n) => Fold::Value(i64::from(n == 0)),
        other => other,
    }
}

fn take_expr_op(parser: &mut Parser<'_>) -> Option<Bin> {
    parser.skip_ws();
    if parser.rest().starts_with("||") {
        return None;
    }
    if parser.eat_dot("bitor") {
        return Some(Bin::Or);
    }
    let op = match parser.rest().chars().next() {
        Some('+') => Some(Bin::Add),
        Some('-') => Some(Bin::Sub),
        Some('|') => Some(Bin::Or),
        _ => None,
    }?;
    parser.at += 1;
    Some(op)
}

fn take_term_op(parser: &mut Parser<'_>) -> Option<Bin> {
    parser.skip_ws();
    if parser.rest().starts_with("<<") {
        parser.at += 2;
        return Some(Bin::Shl);
    }
    if parser.rest().starts_with(">>") {
        parser.at += 2;
        return Some(Bin::Shr);
    }
    if parser.rest().starts_with("&&") {
        return None;
    }
    if parser.eat_dot("shl") {
        return Some(Bin::Shl);
    }
    if parser.eat_dot("shr") {
        return Some(Bin::Shr);
    }
    if parser.eat_dot("mod") {
        return Some(Bin::Mod);
    }
    if parser.eat_dot("bitand") {
        return Some(Bin::And);
    }
    if parser.eat_dot("bitxor") {
        return Some(Bin::Xor);
    }
    let op = match parser.rest().chars().next() {
        Some('*') => Some(Bin::Mul),
        Some('/') => Some(Bin::Div),
        Some('&') => Some(Bin::And),
        Some('^') => Some(Bin::Xor),
        _ => None,
    }?;
    parser.at += 1;
    Some(op)
}

fn fold_bin(left: Fold, right: Fold, op: Bin) -> Fold {
    match (left, right) {
        (Fold::Flag, _) | (_, Fold::Flag) => Fold::Flag,
        (Fold::Value(a), Fold::Value(b)) => match apply_bin(op, a, b) {
            Some(value) => Fold::Value(value),
            None => Fold::Value(a),
        },
        (Fold::Value(a), Fold::None) => Fold::Value(a),
        _ => Fold::None,
    }
}

fn apply_bin(op: Bin, a: i64, b: i64) -> Option<i64> {
    let a32 = a as i32;
    let b32 = b as i32;
    Some(match op {
        Bin::Add => i64::from(a32.wrapping_add(b32)),
        Bin::Sub => i64::from(a32.wrapping_sub(b32)),
        Bin::Mul => i64::from(a32.wrapping_mul(b32)),
        Bin::Div => i64::from(a32.checked_div(b32)?),
        Bin::Mod => i64::from(a32.checked_rem(b32)?),
        Bin::And => i64::from((a as u32) & (b as u32)),
        Bin::Or => i64::from((a as u32) | (b as u32)),
        Bin::Xor => i64::from((a as u32) ^ (b as u32)),
        Bin::Shl => logical_shift(a, b, true)?,
        Bin::Shr => logical_shift(a, b, false)?,
    })
}

fn logical_shift(a: i64, count: i64, left: bool) -> Option<i64> {
    if !(0..32).contains(&count) {
        return None;
    }
    let count = u32::try_from(count).unwrap_or(0);
    let bits = a as u32;
    Some(i64::from(if left { bits << count } else { bits >> count }))
}

fn fold_not(value: Fold) -> Fold {
    match value {
        Fold::Value(n) => Fold::Value(i64::from(!(n as u32))),
        other => other,
    }
}

fn fold_neg(value: Fold) -> Fold {
    match value {
        Fold::Value(n) => Fold::Value(i64::from((n as i32).wrapping_neg())),
        other => other,
    }
}

fn fold_byte(value: Fold, shift: u32) -> Fold {
    match value {
        Fold::Value(n) => Fold::Value(i64::from((n as u32 >> shift) & 0xFF)),
        other => other,
    }
}

struct Step {
    /// 1-based line in the file being scanned. Lines spliced from an include
    /// stay `None` because that file is scanned on its own.
    report: Option<usize>,
    lower: String,
}

struct ConstEnv {
    known: HashMap<String, i64>,
    poison: HashSet<String>,
}

enum Charmap {
    No,
    /// A `.charmap` line that did not fold. Later character constants fail closed.
    Opaque,
    Set(usize, u8),
}

/// Fold literals, then walk the file in order so `.charmap` and includes
/// apply where ca65 inserts them.
fn flag_coprocessor(path: &Path, text: &str, rel: &str, out: &mut Vec<Violation>) {
    let mut seen = HashSet::new();
    if let Ok(canon) = path.plain_canonicalize() {
        seen.insert(canon);
    }
    let mut steps = Vec::new();
    expand_steps(path, text, 0, true, &mut seen, &mut steps);
    for (step, hit) in steps.iter().zip(r4_hits(&steps)) {
        if hit && let Some(line) = step.report {
            out.push(Violation {
                rule: "R4",
                path: rel.to_string(),
                line,
                detail: "SA-1 or Super FX register operand".to_string(),
            });
        }
    }
}

/// Byte length and address class for each 65816 opcode.
/// Class 1 is a 16-bit absolute operand. Class 2 is a 24-bit operand.
/// Class 0 is everything else, including immediates, branches, and block moves.
const OP_SHAPE: [(u8, u8); 256] = [
    (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0),
    (1, 0), (2, 0), (1, 0), (1, 0), (3, 1), (3, 1), (3, 1), (4, 2),
    (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0),
    (1, 0), (3, 1), (1, 0), (1, 0), (3, 1), (3, 1), (3, 1), (4, 2),
    (3, 1), (2, 0), (4, 2), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0),
    (1, 0), (2, 0), (1, 0), (1, 0), (3, 1), (3, 1), (3, 1), (4, 2),
    (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0),
    (1, 0), (3, 1), (1, 0), (1, 0), (3, 1), (3, 1), (3, 1), (4, 2),
    (1, 0), (2, 0), (2, 0), (2, 0), (3, 0), (2, 0), (2, 0), (2, 0),
    (1, 0), (2, 0), (1, 0), (1, 0), (3, 1), (3, 1), (3, 1), (4, 2),
    (2, 0), (2, 0), (2, 0), (2, 0), (3, 0), (2, 0), (2, 0), (2, 0),
    (1, 0), (3, 1), (1, 0), (1, 0), (4, 2), (3, 1), (3, 1), (4, 2),
    (1, 0), (2, 0), (3, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0),
    (1, 0), (2, 0), (1, 0), (1, 0), (3, 1), (3, 1), (3, 1), (4, 2),
    (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0),
    (1, 0), (3, 1), (1, 0), (1, 0), (3, 1), (3, 1), (3, 1), (4, 2),
    (2, 0), (2, 0), (3, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0),
    (1, 0), (2, 0), (1, 0), (1, 0), (3, 1), (3, 1), (3, 1), (4, 2),
    (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0),
    (1, 0), (3, 1), (1, 0), (1, 0), (3, 1), (3, 1), (3, 1), (4, 2),
    (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0),
    (1, 0), (2, 0), (1, 0), (1, 0), (3, 1), (3, 1), (3, 1), (4, 2),
    (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0),
    (1, 0), (3, 1), (1, 0), (1, 0), (3, 1), (3, 1), (3, 1), (4, 2),
    (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0),
    (1, 0), (2, 0), (1, 0), (1, 0), (3, 1), (3, 1), (3, 1), (4, 2),
    (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0),
    (1, 0), (3, 1), (1, 0), (1, 0), (3, 1), (3, 1), (3, 1), (4, 2),
    (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0), (2, 0),
    (1, 0), (2, 0), (1, 0), (1, 0), (3, 1), (3, 1), (3, 1), (4, 2),
    (2, 0), (2, 0), (2, 0), (2, 0), (3, 1), (2, 0), (2, 0), (2, 0),
    (1, 0), (3, 1), (1, 0), (1, 0), (3, 1), (3, 1), (3, 1), (4, 2),
];

struct Emit<'a> {
    known: &'a HashMap<String, i64>,
    poison: &'a HashSet<String>,
    charmap: &'a [u8; 256],
    opaque: bool,
    facts: &'a Facts<'a>,
}

/// Concrete prefix of one data directive, judged as 65816 code.
/// Leading one-byte opcodes are skipped. The next instruction is the one
/// that counts. A later instruction in those bytes is not decoded, so a
/// math table whose second opcode lands in the window stays clean.
/// A relocatable item ends the prefix. The stream walker judges that
/// unfinished operand, including one that finishes on a later data line.
/// An out-of-range item does not assemble, and it is not a hit by itself.
fn emitted_operand(
    line: &str,
    known: &HashMap<String, i64>,
    poison: &HashSet<String>,
    charmap: &[u8; 256],
    opaque: bool,
    facts: &Facts<'_>,
) -> bool {
    let (_, rest) = split_labels(line);
    let Some((width, big, args)) = emit_head(rest) else {
        return false;
    };
    let emit = Emit {
        known,
        poison,
        charmap,
        opaque,
        facts,
    };
    let Some((bytes, hole)) = emit_bytes(args, width, big, &emit) else {
        return false;
    };
    judge_fresh(&bytes, hole.is_some()).0
}

fn emit_head(line: &str) -> Option<(i64, bool, &str)> {
    let line = line.trim_start();
    if let Some(args) = strip_word(line, ".byte").or_else(|| strip_word(line, ".byt")) {
        return Some((1, false, args));
    }
    if let Some(args) = strip_word(line, ".word").or_else(|| strip_word(line, ".addr")) {
        return Some((2, false, args));
    }
    if let Some(args) = strip_word(line, ".dbyt") {
        return Some((2, true, args));
    }
    if let Some(args) = strip_word(line, ".faraddr") {
        return Some((3, false, args));
    }
    if let Some(args) = strip_word(line, ".dword") {
        return Some((4, false, args));
    }
    None
}

/// Concrete bytes, then the width of the first item that did not fold.
/// Items after that hole are not read.
fn emit_bytes(
    args: &str,
    width: i64,
    big: bool,
    emit: &Emit<'_>,
) -> Option<(Vec<u8>, Option<usize>)> {
    let args = args.trim();
    if args.is_empty() {
        return None;
    }
    let items = split_items(args)?;
    if items.is_empty() {
        return None;
    }
    let mut bytes = Vec::new();
    for item in items {
        let Some(part) = emit_item(item, width, big, emit) else {
            let hole = usize::try_from(width).ok().filter(|n| (1..=4).contains(n))?;
            return Some((bytes, Some(hole)));
        };
        bytes.extend(part);
    }
    Some((bytes, None))
}

fn emit_item(item: &str, width: i64, big: bool, emit: &Emit<'_>) -> Option<Vec<u8>> {
    let item = item.trim();
    if item.is_empty() {
        return None;
    }
    if item.as_bytes().first() == Some(&b'"') {
        return emit_string(item, width, emit);
    }
    let (value, rest) = eval_rest(
        item,
        emit.known,
        emit.poison,
        emit.charmap,
        emit.opaque,
        emit.facts,
    );
    if !rest.trim().is_empty() {
        return None;
    }
    let Fold::Value(n) = value else {
        return None;
    };
    let shift = u32::try_from(width.checked_mul(8)?).ok()?;
    let limit = 1i64.checked_shl(shift)?;
    if n < 0 || n >= limit {
        return None;
    }
    Some(pack_item(n, width, big))
}

fn emit_string(item: &str, width: i64, emit: &Emit<'_>) -> Option<Vec<u8>> {
    if width != 1 || emit.opaque {
        return None;
    }
    let rest = item.strip_prefix('"')?;
    let end = rest.find('"')?;
    if !rest[end + 1..].trim().is_empty() {
        return None;
    }
    let mut out = Vec::new();
    for byte in rest[..end].bytes() {
        if !byte.is_ascii() {
            return None;
        }
        out.push(emit.charmap[usize::from(byte)]);
    }
    Some(out)
}

fn pack_item(value: i64, width: i64, big: bool) -> Vec<u8> {
    let count = width as usize;
    (0..count)
        .map(|index| {
            let shift = if big {
                (count - 1 - index) * 8
            } else {
                index * 8
            };
            ((value >> shift) & 0xff) as u8
        })
        .collect()
}

/// Judge one fresh concrete prefix. The leftover is an unfinished instruction
/// when the bytes ran out before it completed. `stopped` means a relocatable
/// item ended the prefix: this function does not flag that hole. The stream
/// walker does, once it knows whether a later byte proves the bank.
fn judge_fresh(bytes: &[u8], stopped: bool) -> (bool, Vec<u8>) {
    let mut i = 0;
    while i < bytes.len() {
        let (len, class) = OP_SHAPE[usize::from(bytes[i])];
        let len = usize::from(len);
        if len == 1 && class == 0 {
            i += 1;
            continue;
        }
        if i + len > bytes.len() {
            if stopped {
                return (false, Vec::new());
            }
            return (false, bytes[i..].to_vec());
        }
        return (opcode_window(&bytes[i..], len, class), Vec::new());
    }
    (false, Vec::new())
}

fn opcode_window(bytes: &[u8], len: usize, class: u8) -> bool {
    let addr = match class {
        1 if len >= 3 => i64::from(u16::from_le_bytes([bytes[1], bytes[2]])),
        2 if len >= 4 => {
            i64::from(bytes[1]) | (i64::from(bytes[2]) << 8) | (i64::from(bytes[3]) << 16)
        }
        _ => return false,
    };
    in_coprocessor_window(addr)
}

/// One unfinished data instruction. `None` is a byte that did not fold.
enum Stream {
    Hit,
    /// The instruction is finished, or it cannot be a window operand.
    Stop,
    Keep(Vec<Option<u8>>),
}

/// Continue one unfinished data instruction into the next data line or `.res`.
/// A control directive drops it. A finished instruction is not decoded further.
/// A class-2 address whose bank byte is a concrete non-zero value is outside
/// the window even when the low 16 bits are still a label.
fn data_stream_hit(
    line: &str,
    emit: &Emit<'_>,
    defs: &HashMap<String, MacroDef>,
    pending: &RefCell<Vec<Option<u8>>>,
) -> bool {
    let (_, rest) = split_labels(line);
    let rest = rest.trim();
    if rest.is_empty() || keeps_data_pending(rest) {
        return false;
    }
    if matches!(classify_call(line, defs), Class::Call(_, _)) {
        return false;
    }
    if let Some((width, big, args)) = emit_head(rest) {
        let Some((bytes, hole)) = emit_bytes(args, width, big, emit) else {
            return drop_pending(pending);
        };
        return feed_pending(pending, &bytes, hole);
    }
    if let Some(args) = strip_word(rest, ".res") {
        let Some((bytes, hole)) = res_bytes(args, emit) else {
            return drop_pending(pending);
        };
        return feed_pending(pending, &bytes, hole);
    }
    drop_pending(pending)
}

/// A repeat index is substituted by the repeat walker. Treating it as a
/// relocatable here would flag a value that can sit outside the window.
fn line_data_hit(
    line: &str,
    emit: &Emit<'_>,
    defs: &HashMap<String, MacroDef>,
    pending: &RefCell<Vec<Option<u8>>>,
    stack: &[Frame],
) -> bool {
    let (_, rest) = split_labels(line);
    let rest = rest.trim();
    let indexed = stack.iter().any(|frame| {
        frame.index
            .as_ref()
            .is_some_and(|name| contains_ident(rest, name))
    });
    if indexed && (emit_head(rest).is_some() || strip_word(rest, ".res").is_some()) {
        return drop_pending(pending);
    }
    data_stream_hit(line, emit, defs, pending)
}

fn keeps_data_pending(rest: &str) -> bool {
    introduced_equate(rest).is_some()
        || define_line(rest)
        || [
            ".charmap",
            ".p816",
            ".p02",
            ".pushcpu",
            ".popcpu",
            ".p02x",
            ".pc02",
            ".psc02",
            ".pwc02",
            ".pce02",
            ".p4510",
            ".p45gs02",
            ".p6280",
            ".pm740",
            ".pdtv",
            ".psweet16",
            ".a8",
            ".a16",
            ".i8",
            ".i16",
            ".smart",
            ".feature",
            ".include",
            ".incbin",
            ".import",
            ".importzp",
            ".export",
            ".exportzp",
            ".global",
            ".globalzp",
            ".assert",
            ".warning",
            ".error",
            ".dbg",
            ".setcpu",
        ]
        .iter()
        .any(|word| strip_word(rest, word).is_some())
}

fn res_bytes(args: &str, emit: &Emit<'_>) -> Option<(Vec<u8>, Option<usize>)> {
    let items = split_items(args)?;
    if items.is_empty() || items.len() > 2 {
        return None;
    }
    let count = fold_byte_count(items[0], emit)?;
    let n = usize::try_from(count.min(4)).ok()?;
    if items.len() == 2 {
        let Some(part) = emit_item(items[1], 1, false, emit) else {
            return Some((Vec::new(), Some(n)));
        };
        if part.len() != 1 {
            return None;
        }
        return Some((vec![part[0]; n], None));
    }
    Some((vec![0; n], None))
}

fn fold_byte_count(text: &str, emit: &Emit<'_>) -> Option<i64> {
    let (value, rest) = eval_rest(
        text,
        emit.known,
        emit.poison,
        emit.charmap,
        emit.opaque,
        emit.facts,
    );
    if !rest.trim().is_empty() {
        return None;
    }
    match value {
        Fold::Value(n) if n >= 0 => Some(n),
        _ => None,
    }
}

fn feed_pending(
    pending: &RefCell<Vec<Option<u8>>>,
    bytes: &[u8],
    hole: Option<usize>,
) -> bool {
    let mut buf = pending.borrow().clone();
    buf.extend(bytes.iter().copied().map(Some));
    if let Some(n) = hole {
        buf.extend(std::iter::repeat_n(None, n));
    }
    match classify_stream(&buf) {
        Stream::Hit => {
            pending.borrow_mut().clear();
            true
        }
        Stream::Stop => {
            pending.borrow_mut().clear();
            false
        }
        Stream::Keep(rest) => {
            *pending.borrow_mut() = rest;
            false
        }
    }
}

/// Stopping the stream is a hit when a hole could still be a window address.
/// A concrete unfinished instruction is not: the bytes simply ran out.
fn drop_pending(pending: &RefCell<Vec<Option<u8>>>) -> bool {
    let buf = std::mem::take(&mut *pending.borrow_mut());
    dangerous(&buf)
}

fn dangerous(slots: &[Option<u8>]) -> bool {
    let Some(op) = slots.first().copied().flatten() else {
        return false;
    };
    if slots.iter().all(|slot| slot.is_some()) {
        return false;
    }
    let (_, class) = OP_SHAPE[usize::from(op)];
    match class {
        1 => true,
        2 => !nonzero_bank(slots),
        _ => false,
    }
}

fn nonzero_bank(slots: &[Option<u8>]) -> bool {
    matches!(slots.get(3).copied().flatten(), Some(bank) if bank != 0)
}

fn classify_stream(buf: &[Option<u8>]) -> Stream {
    let mut i = 0;
    while i < buf.len() {
        let Some(op) = buf[i] else {
            return Stream::Stop;
        };
        let (len, class) = OP_SHAPE[usize::from(op)];
        let len = usize::from(len);
        if len == 1 && class == 0 {
            i += 1;
            continue;
        }
        let slots = &buf[i..];
        if slots.len() < len {
            return incomplete_stream(slots, class);
        }
        return complete_stream(&slots[..len], class);
    }
    Stream::Stop
}

fn incomplete_stream(slots: &[Option<u8>], class: u8) -> Stream {
    let hole = slots.iter().any(|slot| slot.is_none());
    if !hole || class == 2 {
        // The bank byte of a long operand may still arrive.
        return Stream::Keep(slots.to_vec());
    }
    if class == 1 {
        return Stream::Hit;
    }
    Stream::Stop
}

fn complete_stream(slots: &[Option<u8>], class: u8) -> Stream {
    if let Some(bytes) = slots.iter().copied().collect::<Option<Vec<u8>>>() {
        return if opcode_window(&bytes, bytes.len(), class) {
            Stream::Hit
        } else {
            Stream::Stop
        };
    }
    match class {
        1 => Stream::Hit,
        2 if nonzero_bank(slots) => Stream::Stop,
        2 => Stream::Hit,
        _ => Stream::Stop,
    }
}

fn judge_line(
    line: &str,
    env: &ConstEnv,
    charmap: &[u8; 256],
    opaque: bool,
    facts: &Facts<'_>,
) -> (bool, Charmap) {
    let hit = coprocessor_parts(line, &env.known, &env.poison, charmap, opaque, facts)
        || emitted_operand(line, &env.known, &env.poison, charmap, opaque, facts);
    let update = charmap_update(line, &env.known, &env.poison, charmap, opaque, facts);
    (hit, update)
}

fn apply_charmap(update: Charmap, charmap: &mut [u8; 256], opaque: &mut bool) {
    match update {
        Charmap::No => {}
        Charmap::Opaque => *opaque = true,
        Charmap::Set(index, value) => charmap[index] = value,
    }
}

/// ca65 runs a repeat body once per index, from 0 up to the count.
/// 4096 covers the tables in this tree. A wider literal count is rejected
/// when the body uses the index, so a long range cannot hide `$3000`.
const REPEAT_CAP: i64 = 4096;

/// Nested calls past this are rejected. The bench macros nest once.
const MACRO_DEPTH: u32 = 8;

/// Body lines judged while expanding one source line. Past this, reject.
const MACRO_BUDGET: i32 = 16384;

enum RepCount {
    Value(i64),
    /// The count is outside the cap, or it is not a pure expression.
    Wide,
    /// A name with no literal value, such as a macro parameter.
    Unknown,
}

struct Frame {
    index: Option<String>,
    count: RepCount,
}

struct Check<'a> {
    env: &'a ConstEnv,
    defs: &'a HashMap<String, MacroDef>,
    charmap: &'a [u8; 256],
    opaque: bool,
    depth: u32,
    budget: &'a Cell<i32>,
    /// Symbols whose definition ca65 has already passed.
    defined: &'a HashSet<String>,
    /// Label widths and struct layout shared with the caller. A macro body
    /// writes into this same map, so a size defined by the call stays visible.
    sym: &'a Sym,
    /// Macro names closed by `.endmacro` or `.endmac` on an earlier line.
    macros: &'a HashSet<String>,
    cpu: &'a Cell<Cpu>,
    width: &'a Width,
    /// File equates, corrected when a macro selects a new CPU.
    live_known: &'a RefCell<HashMap<String, i64>>,
    live_poison: &'a RefCell<HashSet<String>>,
    /// Bytes of one unfinished data instruction. `None` is a byte that did not
    /// fold. A later instruction is not kept.
    pending: &'a RefCell<Vec<Option<u8>>>,
    uses: &'a UseSets,
    /// Record uses on this line. An equate's right-hand side is recorded
    /// by `apply_line_equate`, so the hit scan leaves this false there.
    record: bool,
    maybe: bool,
}

fn r4_hits(steps: &[Step]) -> Vec<bool> {
    let env = const_env(steps);
    let defs = collect_macros(steps);
    let mut charmap = identity_map();
    let mut opaque = false;
    let mut defined = HashSet::new();
    let sym = Sym::new();
    let mut macros = HashSet::new();
    let mut open = Vec::new();
    let mut regions = Regions {
        conds: Vec::new(),
        repeats: Vec::new(),
    };
    let mut hits = Vec::with_capacity(steps.len());
    let mut stack: Vec<Frame> = Vec::new();
    let cpu = Cell::new(Cpu::M6502);
    let width = Width::from_start(Start::stock());
    let live_known = RefCell::new(env.known.clone());
    let live_poison = RefCell::new(env.poison.clone());
    let pending = RefCell::new(Vec::<Option<u8>>::new());
    let uses = UseSets::new();
    for step in steps {
        // The directive on this line selects the CPU for this line's fold
        // and for every later line. A `.p816` inside a macro definition
        // stays text until the call.
        sync_cpu(&step.lower, &cpu, !open.is_empty(), &regions);
        sync_width(&step.lower, &cpu, &width, !open.is_empty(), &regions);
        bind_labels(&step.lower, &mut defined);
        let (record, maybe) = line_mode(!open.is_empty(), &regions);
        let before = uses.snapshot();
        // A dead line can still expand a call. That call must not keep a size.
        let saved_sym = if region_maybe(&regions) {
            None
        } else {
            Some(sym.snapshot())
        };
        let equate_hit = apply_line_equate(
            &step.lower,
            &LiveEq {
                cpu: cpu.get(),
                acc: width.acc.get(),
                idx: width.idx.get(),
                regions: &regions,
                in_macro: !open.is_empty(),
                defined: &defined,
                sym: &sym,
                macros: &macros,
                charmap: &charmap,
                opaque,
                known: &live_known,
                poison: &live_poison,
                uses: &uses,
                record,
                maybe,
            },
        );
        let snap = ConstEnv {
            known: live_known.borrow().clone(),
            poison: live_poison.borrow().clone(),
        };
        let sure_equate =
            introduced_equate(&step.lower).is_some() && region_sure(&regions) && open.is_empty();
        // The equate parse already recorded the right-hand side, left to
        // right. A second parse would see those uses too early.
        // A `.define` is the same kind of line when it contains `.referenced`.
        let ref_equate = has_ref_func(&step.lower)
            && (sure_equate
                || (define_line(&step.lower) && region_sure(&regions) && open.is_empty()));
        let scan_uses = if sure_equate || ref_equate { &before } else { &uses };
        let scan_record = record && !sure_equate && !ref_equate;
        let scan_maybe = maybe && !sure_equate && !ref_equate;
        let line_facts = Facts {
            defined: &defined,
            sym: &sym,
            macros: &macros,
            cpu: cpu.get(),
            acc: width.acc.get(),
            idx: width.idx.get(),
            uses: Some(scan_uses),
            record: scan_record,
            maybe: scan_maybe,
        };
        let stream = line_data_hit(
            &step.lower,
            &Emit {
                known: &snap.known,
                poison: &snap.poison,
                charmap: &charmap,
                opaque,
                facts: &line_facts,
            },
            &defs,
            &pending,
            &stack,
        );
        let repeated = repeat_header(&step.lower, &snap, &charmap, opaque, &line_facts).map(|frame| {
            let hit = if ref_equate {
                stream
                    || equate_hit
                    || literal_in_window(
                        &step.lower,
                        &snap.known,
                        &snap.poison,
                        &charmap,
                        opaque,
                        &line_facts,
                    )
            } else {
                stream
                    || judge_line(&step.lower, &snap, &charmap, opaque, &line_facts).0
                    || (sure_equate && equate_hit)
            };
            let update = charmap_update(
                &step.lower,
                &snap.known,
                &snap.poison,
                &charmap,
                opaque,
                &line_facts,
            );
            (frame, hit, update)
        });
        if let Some((frame, hit, update)) = repeated {
            if reparsed_condition(&step.lower) && record {
                uses.restore(&before);
            }
            hits.push(hit);
            apply_charmap(update, &mut charmap, &mut opaque);
            if let Some(saved) = &saved_sym {
                sym.restore(saved);
            }
            record_line(
                &step.lower,
                &mut defined,
                Sizes {
                    sym: &sym,
                    publish: layout_publish(open.is_empty(), &regions),
                },
                &macros,
                &snap.known,
                &snap.poison,
                (&charmap, opaque, mode_now(&cpu, &width)),
            );
            note_line(
                &step.lower,
                &mut open,
                &mut macros,
                &mut regions,
                fold_ctx(&snap, &charmap, opaque, mode_now(&cpu, &width), Some(&uses), record, maybe),
                &defined,
                &sym,
            );
            stack.push(frame);
            continue;
        }
        if is_endrepeat(&step.lower) {
            stack.pop();
        }
        // A call in a dead region can still hide `$3000` in its body, so the
        // body is scanned. The CPU, equates, and references from that body
        // do not leak, because the call itself does not assemble.
        let saved_cpu = cpu.get();
        let saved_width = width.snapshot();
        let saved_known = live_known.borrow().clone();
        let saved_poison = live_poison.borrow().clone();
        let budget = Cell::new(MACRO_BUDGET);
        let hit = if ref_equate {
            stream
                || equate_hit
                || literal_in_window(
                    &step.lower,
                    &snap.known,
                    &snap.poison,
                    &charmap,
                    opaque,
                    &line_facts,
                )
        } else {
            let check = Check {
                env: &snap,
                defs: &defs,
                charmap: &charmap,
                opaque,
                depth: 0,
                budget: &budget,
                defined: &defined,
                sym: &sym,
                macros: &macros,
                cpu: &cpu,
                width: &width,
                live_known: &live_known,
                live_poison: &live_poison,
                pending: &pending,
                uses: scan_uses,
                record: scan_record,
                maybe: scan_maybe,
            };
            stream || stacked_hits(&step.lower, &stack, &check) || (sure_equate && equate_hit)
        };
        if !region_maybe(&regions) {
            cpu.set(saved_cpu);
            width.restore(saved_width);
            *live_known.borrow_mut() = saved_known;
            *live_poison.borrow_mut() = saved_poison;
            uses.restore(&before);
            if let Some(saved) = &saved_sym {
                sym.restore(saved);
            }
        } else if reparsed_condition(&step.lower) && record {
            uses.restore(&before);
        }
        hits.push(hit);
        let after = ConstEnv {
            known: live_known.borrow().clone(),
            poison: live_poison.borrow().clone(),
        };
        let charm = Facts {
            defined: &defined,
            sym: &sym,
            macros: &macros,
            cpu: cpu.get(),
            acc: width.acc.get(),
            idx: width.idx.get(),
            uses: Some(&uses),
            record: false,
            maybe: false,
        };
        let update = charmap_update(
            &step.lower,
            &after.known,
            &after.poison,
            &charmap,
            opaque,
            &charm,
        );
        apply_charmap(update, &mut charmap, &mut opaque);
        record_line(
            &step.lower,
            &mut defined,
            Sizes {
                sym: &sym,
                publish: layout_publish(open.is_empty(), &regions),
            },
            &macros,
            &after.known,
            &after.poison,
            (&charmap, opaque, mode_now(&cpu, &width)),
        );
        note_line(
            &step.lower,
            &mut open,
            &mut macros,
            &mut regions,
            fold_ctx(&after, &charmap, opaque, mode_now(&cpu, &width), Some(&uses), record, maybe),
            &defined,
            &sym,
        );
    }
    if dangerous(&pending.borrow())
        && let Some(last) = hits.last_mut()
    {
        *last = true;
    }
    hits
}

fn fold_ctx<'a>(
    env: &'a ConstEnv,
    charmap: &'a [u8; 256],
    opaque: bool,
    mode: Mode,
    uses: Option<&'a UseSets>,
    record: bool,
    maybe: bool,
) -> FoldCtx<'a> {
    FoldCtx {
        known: &env.known,
        poison: &env.poison,
        charmap,
        opaque,
        cpu: mode.cpu,
        acc: mode.acc,
        idx: mode.idx,
        uses,
        record,
        maybe,
    }
}

fn is_endrepeat(line: &str) -> bool {
    strip_word(line.trim(), ".endrepeat").is_some()
}

fn repeat_header(
    line: &str,
    env: &ConstEnv,
    charmap: &[u8; 256],
    opaque: bool,
    facts: &Facts<'_>,
) -> Option<Frame> {
    let rest = strip_word(line.trim(), ".repeat")?;
    let (count_src, index, bad) = split_repeat(rest);
    let count = if bad || count_src.is_empty() {
        RepCount::Wide
    } else {
        let (value, leftover) =
            eval_rest(&count_src, &env.known, &env.poison, charmap, opaque, facts);
        match value {
            Fold::Value(n) if leftover.is_empty() && (0..=REPEAT_CAP).contains(&n) => {
                RepCount::Value(n)
            }
            Fold::None => RepCount::Unknown,
            _ => RepCount::Wide,
        }
    };
    Some(Frame { index, count })
}

/// Split `.repeat` into the count text and the optional index name.
/// `bad` means the remainder was not an index name.
fn split_repeat(rest: &str) -> (String, Option<String>, bool) {
    let rest = rest.trim_start();
    let bytes = rest.as_bytes();
    let mut depth = 0i32;
    let mut in_string = false;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            in_string = !in_string;
        } else if !in_string && depth == 0 && bytes[i] == b',' {
            let count = rest[..i].trim().to_string();
            let after = rest[i + 1..].trim_start();
            let Some((name, tail)) = take_name(after) else {
                return (count, None, true);
            };
            return (count, Some(name), !tail.trim().is_empty());
        } else if !in_string && bytes[i] == b'(' {
            depth += 1;
        } else if !in_string && bytes[i] == b')' {
            depth -= 1;
        }
        i += 1;
    }
    (rest.trim().to_string(), None, false)
}

fn stacked_hits(line: &str, stack: &[Frame], check: &Check<'_>) -> bool {
    let facts = check_facts(check);
    if judge_line(line, check.env, check.charmap, check.opaque, &facts).0 {
        return true;
    }
    for frame in stack {
        if matches!(frame.count, RepCount::Wide)
            && frame
                .index
                .as_ref()
                .is_some_and(|name| contains_ident(line, name))
        {
            return true;
        }
    }
    let valued: Vec<(String, i64)> = stack
        .iter()
        .filter_map(|frame| match (&frame.index, &frame.count) {
            (Some(name), RepCount::Value(n)) if *n > 0 => Some((name.clone(), *n)),
            _ => None,
        })
        .collect();
    if valued.is_empty() || !valued.iter().any(|(name, _)| contains_ident(line, name)) {
        return expand_call(line, check);
    }
    let mut product = 1i64;
    for (_, count) in &valued {
        product = product.saturating_mul(*count);
        if product > REPEAT_CAP {
            return true;
        }
    }
    let mut bound = HashMap::new();
    search_repeat(&valued, 0, &mut bound, line, check)
}

fn search_repeat(
    valued: &[(String, i64)],
    depth: usize,
    bound: &mut HashMap<String, i64>,
    line: &str,
    check: &Check<'_>,
) -> bool {
    if check.budget.get() <= 0 {
        return true;
    }
    if depth == valued.len() {
        let saved = check.pending.borrow().clone();
        let substituted = apply_bindings(line, bound);
        let hit = content_hits(&substituted, check);
        *check.pending.borrow_mut() = saved;
        return hit;
    }
    let (name, count) = &valued[depth];
    for value in 0..*count {
        bound.insert(name.clone(), value);
        if search_repeat(valued, depth + 1, bound, line, check) {
            return true;
        }
    }
    bound.remove(name);
    false
}

fn content_hits(line: &str, check: &Check<'_>) -> bool {
    let facts = check_facts(check);
    if judge_line(line, check.env, check.charmap, check.opaque, &facts).0 {
        return true;
    }
    expand_call(line, check)
}

fn check_facts<'a>(check: &'a Check<'_>) -> Facts<'a> {
    Facts {
        defined: check.defined,
        sym: check.sym,
        macros: check.macros,
        cpu: check.cpu.get(),
        acc: check.width.acc.get(),
        idx: check.width.idx.get(),
        uses: Some(check.uses),
        record: check.record,
        maybe: check.maybe,
    }
}

fn apply_bindings(line: &str, bound: &HashMap<String, i64>) -> String {
    let text: HashMap<String, String> = bound
        .iter()
        .map(|(name, value)| (name.clone(), value.to_string()))
        .collect();
    apply_text(line, &text)
}

fn apply_text(line: &str, bound: &HashMap<String, String>) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    let mut in_string = false;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            in_string = !in_string;
            out.push('"');
            i += 1;
            continue;
        }
        if !in_string
            && bytes[i] == b'\''
            && i + 2 < bytes.len()
            && bytes[i + 1] != b'\''
            && bytes[i + 2] == b'\''
        {
            out.push_str(&line[i..i + 3]);
            i += 3;
            continue;
        }
        if !in_string
            && let Some((name, value)) = bound.iter().find(|(name, _)| ident_at(bytes, i, name))
        {
            out.push_str(value);
            i += name.len();
            continue;
        }
        let ch = line[i..].chars().next().unwrap_or('\u{FFFD}');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn contains_ident(line: &str, name: &str) -> bool {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut in_string = false;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            in_string = !in_string;
        } else if !in_string && ident_at(bytes, i, name) {
            return true;
        }
        i += 1;
    }
    false
}

fn ident_at(bytes: &[u8], i: usize, name: &str) -> bool {
    let name = name.as_bytes();
    if !bytes[i..].starts_with(name) {
        return false;
    }
    if i > 0 && is_ident_byte(bytes[i - 1]) {
        return false;
    }
    let after = i + name.len();
    !bytes.get(after).is_some_and(|c| is_ident_byte(*c))
}

fn is_ident_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

struct MacroDef {
    params: Vec<String>,
    body: Vec<String>,
    /// Redefined, nested, unclosed, or not a parameter list. A call is rejected.
    bad: bool,
}

fn collect_macros(steps: &[Step]) -> HashMap<String, MacroDef> {
    let mut out = HashMap::new();
    let mut current_name: Option<String> = None;
    let mut current: Option<MacroDef> = None;
    let mut depth = 0u32;
    for step in steps {
        let line = step.lower.trim();
        if let Some((name, params, header_bad)) = macro_header(line) {
            if depth == 0 {
                current_name = Some(name);
                current = Some(MacroDef {
                    params,
                    body: Vec::new(),
                    bad: header_bad,
                });
                depth = 1;
            } else if let Some(def) = current.as_mut() {
                def.bad = true;
                def.body.push(step.lower.clone());
                depth += 1;
            }
            continue;
        }
        if let Some(end_bad) = endmacro_trailing(line) {
            if depth == 0 {
                continue;
            }
            depth -= 1;
            if depth == 0 {
                if let (Some(name), Some(mut def)) = (current_name.take(), current.take()) {
                    if end_bad {
                        def.bad = true;
                    }
                    insert_macro(&mut out, name, def);
                }
            } else if let Some(def) = current.as_mut() {
                def.bad = true;
                def.body.push(step.lower.clone());
            }
            continue;
        }
        if depth > 0 {
            if let Some(def) = current.as_mut() {
                def.body.push(step.lower.clone());
            }
            continue;
        }
        if let Some((name, params, body, header_bad)) = define_macro(line) {
            insert_macro(
                &mut out,
                name,
                MacroDef {
                    params,
                    body: vec![body],
                    bad: header_bad,
                },
            );
        }
    }
    if let (Some(name), Some(mut def)) = (current_name, current) {
        def.bad = true;
        insert_macro(&mut out, name, def);
    }
    out
}

fn insert_macro(out: &mut HashMap<String, MacroDef>, name: String, def: MacroDef) {
    match out.entry(name) {
        std::collections::hash_map::Entry::Occupied(mut slot) => {
            slot.get_mut().bad = true;
        }
        std::collections::hash_map::Entry::Vacant(slot) => {
            slot.insert(def);
        }
    }
}

/// `.macro` and `.mac`. `.macpack` does not match `.mac`.
fn macro_header(line: &str) -> Option<(String, Vec<String>, bool)> {
    let rest = if let Some(rest) = strip_word(line, ".macro") {
        rest
    } else {
        strip_word(line, ".mac")?
    };
    let (name, after) = take_name(rest)?;
    let after = after.trim();
    if after.is_empty() {
        return Some((name, Vec::new(), false));
    }
    let mut params = Vec::new();
    let mut bad = false;
    let mut seen = HashSet::new();
    for part in after.split(',') {
        let part = part.trim();
        let Some((param, tail)) = take_name(part) else {
            bad = true;
            continue;
        };
        if !tail.trim().is_empty() || !seen.insert(param.clone()) {
            bad = true;
        }
        params.push(param);
    }
    Some((name, params, bad))
}

/// `Some(trailing junk)` when the line closes a macro.
fn endmacro_trailing(line: &str) -> Option<bool> {
    let rest = if let Some(rest) = strip_word(line, ".endmacro") {
        rest
    } else {
        strip_word(line, ".endmac")?
    };
    Some(!rest.is_empty())
}

/// `.define name(args) replacement`, including a space before the paren.
/// A plain `.define name value` stays an equate.
fn define_macro(line: &str) -> Option<(String, Vec<String>, String, bool)> {
    let rest = strip_word(line, ".define")?;
    let (name, after) = take_name(rest)?;
    let after = after.trim_start();
    if !after.starts_with('(') {
        return None;
    }
    let bytes = after.as_bytes();
    let mut depth = 0i32;
    let mut end = None;
    for (i, c) in bytes.iter().enumerate() {
        if *c == b'(' {
            depth += 1;
        } else if *c == b')' {
            depth -= 1;
            if depth == 0 {
                end = Some(i);
                break;
            }
        }
    }
    let end = end?;
    let inside = &after[1..end];
    let body = after[end + 1..].trim().to_string();
    let mut params = Vec::new();
    let mut bad = body.is_empty();
    let mut seen = HashSet::new();
    if !inside.trim().is_empty() {
        for part in inside.split(',') {
            let part = part.trim();
            let Some((param, tail)) = take_name(part) else {
                bad = true;
                continue;
            };
            if !tail.trim().is_empty() || !seen.insert(param.clone()) {
                bad = true;
            }
            params.push(param);
        }
    }
    Some((name, params, body, bad))
}

enum Class {
    No,
    Bad,
    Call(String, Vec<String>),
}

fn classify_call(line: &str, defs: &HashMap<String, MacroDef>) -> Class {
    let mut rest = line.trim_start();
    loop {
        let Some((name, after)) = take_name(rest) else {
            return Class::No;
        };
        let after = after.trim_start();
        if let Some(next) = after.strip_prefix(':') {
            rest = next.trim_start();
            continue;
        }
        if !defs.contains_key(&name) {
            return Class::No;
        }
        if after.starts_with('=') || strip_word(after, ".set").is_some() {
            return Class::No;
        }
        let Some(args) = split_args(after) else {
            return Class::Bad;
        };
        return Class::Call(name, args);
    }
}

fn split_args(text: &str) -> Option<Vec<String>> {
    let text = text.trim();
    if text.is_empty() {
        return Some(Vec::new());
    }
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut start = 0usize;
    let mut paren = 0i32;
    let mut brace = 0i32;
    let mut in_string = false;
    let mut i = 0usize;
    while i < bytes.len() {
        let c = bytes[i];
        if in_string {
            if c == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if c == b'"' {
            in_string = true;
            i += 1;
            continue;
        }
        if c == b'\'' && i + 2 < bytes.len() && bytes[i + 1] != b'\'' && bytes[i + 2] == b'\'' {
            i += 3;
            continue;
        }
        if c == b'(' {
            paren += 1;
        } else if c == b')' {
            paren -= 1;
            if paren < 0 {
                return None;
            }
        } else if c == b'{' {
            brace += 1;
        } else if c == b'}' {
            brace -= 1;
            if brace < 0 {
                return None;
            }
        } else if c == b',' && paren == 0 && brace == 0 {
            spans.push((start, i));
            start = i + 1;
        }
        i += 1;
    }
    if in_string || paren != 0 || brace != 0 {
        return None;
    }
    spans.push((start, text.len()));
    Some(
        spans
            .into_iter()
            .map(|(from, to)| unwrap_arg(&text[from..to]))
            .collect(),
    )
}

fn unwrap_arg(text: &str) -> String {
    let text = text.trim();
    if text.len() >= 2 && text.starts_with('{') && text.ends_with('}') {
        return text[1..text.len() - 1].trim().to_string();
    }
    text.to_string()
}

fn expand_call(line: &str, check: &Check<'_>) -> bool {
    let (name, args) = match classify_call(line, check.defs) {
        Class::No => return false,
        Class::Bad => return true,
        Class::Call(name, args) => (name, args),
    };
    let Some(def) = check.defs.get(&name) else {
        return false;
    };
    if def.bad || check.depth >= MACRO_DEPTH || args.len() != def.params.len() {
        return true;
    }
    if check.budget.get() <= 0 {
        return true;
    }
    let bound: HashMap<String, String> = def
        .params
        .iter()
        .zip(args.iter())
        .map(|(param, arg)| (param.clone(), arg.clone()))
        .collect();
    let body: Vec<String> = def
        .body
        .iter()
        .map(|body_line| apply_text(body_line, &bound))
        .collect();
    let local = env_with_body(
        check.env,
        &body,
        check.defined,
        check.sym,
        check.macros,
        Start {
            cpu: check.cpu.get(),
            acc: check.width.acc.get(),
            idx: check.width.idx.get(),
            smart: check.width.smart.get(),
        },
    );
    let nested = Check {
        env: &local,
        defs: check.defs,
        charmap: check.charmap,
        opaque: check.opaque,
        depth: check.depth + 1,
        budget: check.budget,
        defined: check.defined,
        sym: check.sym,
        macros: check.macros,
        cpu: check.cpu,
        width: check.width,
        live_known: check.live_known,
        live_poison: check.live_poison,
        pending: check.pending,
        uses: check.uses,
        record: check.record,
        maybe: check.maybe,
    };
    region_hits(&body, &nested)
}

fn region_hits(lines: &[String], check: &Check<'_>) -> bool {
    let mut charmap = *check.charmap;
    let mut opaque = check.opaque;
    let mut defined = check.defined.clone();
    let mut macros = check.macros.clone();
    let mut open = Vec::new();
    let mut regions = Regions {
        conds: Vec::new(),
        repeats: Vec::new(),
    };
    let mut stack: Vec<Frame> = Vec::new();
    for line in lines {
        if check.budget.get() <= 0 {
            return true;
        }
        check.budget.set(check.budget.get() - 1);
        // Body lines run in order. `.p816` on this line is visible to the
        // next line, and it remains selected after the call returns.
        // The caller's arm still applies: a use inside `.if later` stays unsure.
        sync_cpu(line, check.cpu, !open.is_empty(), &regions);
        sync_width(line, check.cpu, check.width, !open.is_empty(), &regions);
        bind_labels(line, &mut defined);
        let (body_record, body_maybe) = line_mode(!open.is_empty(), &regions);
        let record = check.record && body_record;
        let maybe = record && (check.maybe || body_maybe);
        let before = check.uses.snapshot();
        let saved_sym = if region_maybe(&regions) {
            None
        } else {
            Some(check.sym.snapshot())
        };
        let equate_hit = apply_line_equate(
            line,
            &LiveEq {
                cpu: check.cpu.get(),
                acc: check.width.acc.get(),
                idx: check.width.idx.get(),
                regions: &regions,
                in_macro: !open.is_empty(),
                defined: &defined,
                sym: check.sym,
                macros: &macros,
                charmap: &charmap,
                opaque,
                known: check.live_known,
                poison: check.live_poison,
                uses: check.uses,
                record,
                maybe,
            },
        );
        // Hit folding stays on the whole-body constant set. A later equate
        // in this body is already there. The use set is the live one.
        let sure_equate =
            introduced_equate(line).is_some() && region_sure(&regions) && open.is_empty();
        let ref_equate = has_ref_func(line)
            && (sure_equate || (define_line(line) && region_sure(&regions) && open.is_empty()));
        let scan_uses: &UseSets = if sure_equate || ref_equate {
            &before
        } else {
            check.uses
        };
        let scan_record = record && !sure_equate && !ref_equate;
        let scan_maybe = maybe && !sure_equate && !ref_equate;
        let stream = {
            let facts = Facts {
                defined: &defined,
                sym: check.sym,
                macros: &macros,
                cpu: check.cpu.get(),
                acc: check.width.acc.get(),
                idx: check.width.idx.get(),
                uses: Some(scan_uses),
                record: scan_record,
                maybe: scan_maybe,
            };
            line_data_hit(
                line,
                &Emit {
                    known: &check.env.known,
                    poison: &check.env.poison,
                    charmap: &charmap,
                    opaque,
                    facts: &facts,
                },
                check.defs,
                check.pending,
                &stack,
            )
        };
        let repeated = {
            let facts = Facts {
                defined: &defined,
                sym: check.sym,
                macros: &macros,
                cpu: check.cpu.get(),
                acc: check.width.acc.get(),
                idx: check.width.idx.get(),
                uses: Some(scan_uses),
                record: scan_record,
                maybe: scan_maybe,
            };
            repeat_header(line, check.env, &charmap, opaque, &facts).map(|frame| {
                let hit = if ref_equate {
                    stream
                        || equate_hit
                        || literal_in_window(
                            line,
                            &check.env.known,
                            &check.env.poison,
                            &charmap,
                            opaque,
                            &facts,
                        )
                } else {
                    stream
                        || judge_line(line, check.env, &charmap, opaque, &facts).0
                        || (sure_equate && equate_hit)
                };
                let quiet = Facts {
                    defined: &defined,
                    sym: check.sym,
                    macros: &macros,
                    cpu: check.cpu.get(),
                    acc: check.width.acc.get(),
                    idx: check.width.idx.get(),
                    uses: Some(check.uses),
                    record: false,
                    maybe: false,
                };
                let update = charmap_update(
                    line,
                    &check.env.known,
                    &check.env.poison,
                    &charmap,
                    opaque,
                    &quiet,
                );
                (frame, hit, update)
            })
        };
        if let Some((frame, hit, update)) = repeated {
            if reparsed_condition(line) && record {
                check.uses.restore(&before);
            }
            apply_charmap(update, &mut charmap, &mut opaque);
            if let Some(saved) = &saved_sym {
                check.sym.restore(saved);
            }
            record_line(
                line,
                &mut defined,
                Sizes {
                    sym: check.sym,
                    publish: layout_publish(open.is_empty(), &regions),
                },
                &macros,
                &check.env.known,
                &check.env.poison,
                (&charmap, opaque, mode_now(check.cpu, check.width)),
            );
            note_line(
                line,
                &mut open,
                &mut macros,
                &mut regions,
                fold_ctx(
                    check.env,
                    &charmap,
                    opaque,
                    mode_now(check.cpu, check.width),
                    Some(check.uses),
                    record,
                    maybe,
                ),
                &defined,
                check.sym,
            );
            stack.push(frame);
            if hit {
                return true;
            }
            continue;
        }
        if is_endrepeat(line) {
            stack.pop();
        }
        let saved_cpu = check.cpu.get();
        let saved_width = check.width.snapshot();
        let saved_known = check.live_known.borrow().clone();
        let saved_poison = check.live_poison.borrow().clone();
        let hit = {
            let facts = Facts {
                defined: &defined,
                sym: check.sym,
                macros: &macros,
                cpu: check.cpu.get(),
                acc: check.width.acc.get(),
                idx: check.width.idx.get(),
                uses: Some(scan_uses),
                record: scan_record,
                maybe: scan_maybe,
            };
            if ref_equate {
                stream
                    || equate_hit
                    || literal_in_window(
                        line,
                        &check.env.known,
                        &check.env.poison,
                        &charmap,
                        opaque,
                        &facts,
                    )
            } else {
                let here = Check {
                    env: check.env,
                    defs: check.defs,
                    charmap: &charmap,
                    opaque,
                    depth: check.depth,
                    budget: check.budget,
                    defined: &defined,
                    sym: check.sym,
                    macros: &macros,
                    cpu: check.cpu,
                    width: check.width,
                    live_known: check.live_known,
                    live_poison: check.live_poison,
                    pending: check.pending,
                    uses: scan_uses,
                    record: scan_record,
                    maybe: scan_maybe,
                };
                stream || stacked_hits(line, &stack, &here) || (sure_equate && equate_hit)
            }
        };
        if !region_maybe(&regions) {
            check.cpu.set(saved_cpu);
            check.width.restore(saved_width);
            *check.live_known.borrow_mut() = saved_known;
            *check.live_poison.borrow_mut() = saved_poison;
            check.uses.restore(&before);
            if let Some(saved) = &saved_sym {
                check.sym.restore(saved);
            }
        } else if reparsed_condition(line) && record {
            check.uses.restore(&before);
        }
        if hit {
            return true;
        }
        let update = {
            let facts = Facts {
                defined: &defined,
                sym: check.sym,
                macros: &macros,
                cpu: check.cpu.get(),
                acc: check.width.acc.get(),
                idx: check.width.idx.get(),
                uses: Some(check.uses),
                record: false,
                maybe: false,
            };
            charmap_update(
                line,
                &check.env.known,
                &check.env.poison,
                &charmap,
                opaque,
                &facts,
            )
        };
        apply_charmap(update, &mut charmap, &mut opaque);
        record_line(
            line,
            &mut defined,
            Sizes {
                sym: check.sym,
                publish: layout_publish(open.is_empty(), &regions),
            },
            &macros,
            &check.env.known,
            &check.env.poison,
            (&charmap, opaque, mode_now(check.cpu, check.width)),
        );
        note_line(
            line,
            &mut open,
            &mut macros,
            &mut regions,
            fold_ctx(
                check.env,
                &charmap,
                opaque,
                mode_now(check.cpu, check.width),
                Some(check.uses),
                record,
                maybe,
            ),
            &defined,
            check.sym,
        );
    }
    false
}

/// Equates inside an expanded body see the caller's literals. `addr = $2FFF+n`
/// is folded after `n` has been replaced.
fn env_with_body(
    outer: &ConstEnv,
    body: &[String],
    defined: &HashSet<String>,
    sym: &Sym,
    macros: &HashSet<String>,
    start: Start,
) -> ConstEnv {
    let steps: Vec<Step> = body
        .iter()
        .map(|lower| Step {
            report: None,
            lower: lower.clone(),
        })
        .collect();
    const_env_from(
        &steps,
        &outer.known,
        &outer.poison,
        defined,
        sym,
        macros,
        start,
    )
}

fn expand_steps(
    path: &Path,
    text: &str,
    depth: u32,
    report_own: bool,
    seen: &mut HashSet<PathBuf>,
    out: &mut Vec<Step>,
) {
    for (idx, line) in text.lines().enumerate() {
        if depth < 4
            && let Some((joined, body)) = read_same_dir_include(path, line, seen)
        {
            expand_steps(&joined, &body, depth + 1, false, seen, out);
            continue;
        }
        out.push(Step {
            report: if report_own { Some(idx + 1) } else { None },
            lower: lower_code(&code_portion(line)),
        });
    }
}

/// A quoted include with one path component, in this file's directory.
/// A symlink is not followed. The bytes are capped like any other source.
fn read_same_dir_include(
    path: &Path,
    line: &str,
    seen: &mut HashSet<PathBuf>,
) -> Option<(PathBuf, String)> {
    let code = code_portion(line);
    let PathArg::Quoted(name) = directive_path(&code, ".include")? else {
        return None;
    };
    if !same_dir_include_name(&name) {
        return None;
    }
    let joined = path.parent()?.join(&name);
    let meta = fs::symlink_metadata(&joined).ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    let canon = joined.plain_canonicalize().ok()?;
    if !seen.insert(canon) {
        return None;
    }
    let bytes = crate::sfc::read_capped(&joined, SOURCE_READ_CAP).ok()?;
    let body = String::from_utf8(bytes).ok()?;
    Some((joined, body))
}

fn same_dir_include_name(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && !name.starts_with('.')
}

enum Stor {
    No,
    Size(i64),
    Unknown,
}

/// Labels at the start of a line, then the rest of that line.
fn split_labels(line: &str) -> (Vec<String>, &str) {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut labels = Vec::new();
    loop {
        while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
            i += 1;
        }
        let start = i;
        if i >= bytes.len() || !(bytes[i].is_ascii_alphabetic() || bytes[i] == b'_') {
            return (labels, line[start..].trim_start());
        }
        i += 1;
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
            i += 1;
        }
        let mut j = i;
        while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
            j += 1;
        }
        if j < bytes.len() && bytes[j] == b':' && bytes.get(j + 1) != Some(&b':') {
            labels.push(line[start..i].to_string());
            i = j + 1;
            continue;
        }
        return (labels, line[start..].trim_start());
    }
}

fn bind_labels(line: &str, defined: &mut HashSet<String>) {
    for name in split_labels(line).0 {
        defined.insert(name.to_ascii_lowercase());
    }
}

/// A `=` / `:=` / `.set` name becomes defined on the next line. A macro does not.
fn define_line(line: &str) -> bool {
    let (_, rest) = split_labels(line);
    strip_word(rest.trim(), ".define").is_some()
}

fn introduced_equate(line: &str) -> Option<String> {
    let (_, rest) = split_labels(line);
    let line = rest.trim();
    if strip_word(line, ".define").is_some()
        || strip_word(line, ".macro").is_some()
        || strip_word(line, ".mac").is_some()
    {
        return None;
    }
    let (name, after) = take_name(line)?;
    let after = after.trim_start();
    if after.starts_with(":=") || strip_word(after, ".set").is_some() || after.starts_with('=') {
        return Some(name);
    }
    None
}

/// Sizes already passed, and whether this line is allowed to publish more.
struct Sizes<'a> {
    sym: &'a Sym,
    /// False inside a macro definition or a dead `.if` / `.repeat`.
    publish: bool,
}

fn layout_publish(def_closed: bool, regions: &Regions) -> bool {
    def_closed && region_maybe(regions)
}

/// Label widths, struct and union sizes, and field offsets.
/// A size of -1 is poisoned: `.sizeof` of it is rejected.
struct Sym {
    sizes: RefCell<HashMap<String, i64>>,
    offsets: RefCell<HashMap<String, i64>>,
    stack: RefCell<Vec<Lay>>,
}

impl Sym {
    fn new() -> Self {
        Self {
            sizes: RefCell::new(HashMap::new()),
            offsets: RefCell::new(HashMap::new()),
            stack: RefCell::new(Vec::new()),
        }
    }

    fn snapshot(&self) -> Self {
        Self {
            sizes: RefCell::new(self.sizes.borrow().clone()),
            offsets: RefCell::new(self.offsets.borrow().clone()),
            stack: RefCell::new(self.stack.borrow().clone()),
        }
    }

    fn restore(&self, saved: &Sym) {
        *self.sizes.borrow_mut() = saved.sizes.borrow().clone();
        *self.offsets.borrow_mut() = saved.offsets.borrow().clone();
        *self.stack.borrow_mut() = saved.stack.borrow().clone();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LayKind {
    Struct,
    Union,
    Proc,
}

#[derive(Clone)]
struct Mem {
    name: String,
    size: i64,
    rel: i64,
}

/// One open `.struct`, `.union`, `.proc`, or `.scope`.
/// Struct size is `sum`. Union size is `maxw`. `.org` changes `offset` only.
#[derive(Clone)]
struct Lay {
    kind: LayKind,
    name: Option<String>,
    offset: i64,
    sum: i64,
    maxw: i64,
    bad: bool,
    members: Vec<Mem>,
}

struct Eval<'a> {
    known: &'a HashMap<String, i64>,
    poison: &'a HashSet<String>,
    charmap: &'a [u8; 256],
    opaque: bool,
}

enum LayAct {
    Ignore,
    Poison,
    PopProc,
    Close(LayKind, bool),
    Push(LayKind, Option<String>, bool),
    Org(i64),
    Field(Option<String>, i64),
    Tag(Vec<String>, i64),
}

struct Closed {
    parent_scopes: Vec<String>,
    type_name: Option<String>,
    size: i64,
    members: Vec<Mem>,
    parent_layout: bool,
    base: i64,
}

fn lookup_size(sym: &Sym, parts: &[String]) -> Option<i64> {
    lookup_map(&sym.sizes.borrow(), sym, parts)
}

fn lookup_offset(sym: &Sym, parts: &[String]) -> Option<i64> {
    lookup_map(&sym.offsets.borrow(), sym, parts)
}

/// One name walks open scopes. A `::` path is the root key, and also that
/// path under each open scope. Two different values are rejected.
fn lookup_map(map: &HashMap<String, i64>, sym: &Sym, parts: &[String]) -> Option<i64> {
    if parts.is_empty() {
        return None;
    }
    let scopes = {
        let stack = sym.stack.borrow();
        scope_names(&stack)
    };
    let mut found = None;
    if parts.len() > 1 {
        let absolute = parts.join("::");
        consider(map, &absolute, &mut found);
        for len in (1..=scopes.len()).rev() {
            let key = format!("{}::{absolute}", scopes[..len].join("::"));
            consider(map, &key, &mut found);
        }
        return found;
    }
    let name = &parts[0];
    for len in (0..=scopes.len()).rev() {
        consider(map, &qualify(&scopes[..len], name), &mut found);
    }
    found
}

fn consider(map: &HashMap<String, i64>, key: &str, found: &mut Option<i64>) {
    let Some(value) = map.get(key) else {
        return;
    };
    *found = Some(match *found {
        Some(prev) if prev != *value => -1,
        Some(prev) => prev,
        None => *value,
    });
}

fn scope_names(stack: &[Lay]) -> Vec<String> {
    stack.iter().filter_map(|frame| frame.name.clone()).collect()
}

fn qualify(scopes: &[String], name: &str) -> String {
    if scopes.is_empty() {
        name.to_string()
    } else {
        format!("{}::{name}", scopes.join("::"))
    }
}

/// `Point::x`, or `Point` plus a leftover count. A trailing `::` is rejected.
fn split_path(text: &str) -> Option<(Vec<String>, &str)> {
    let mut rest = text.trim();
    if rest.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    loop {
        let (name, after) = take_name(rest)?;
        parts.push(name.to_ascii_lowercase());
        let after = after.trim_start();
        if let Some(more) = after.strip_prefix("::") {
            let more = more.trim_start();
            if more.is_empty() {
                return None;
            }
            rest = more;
            continue;
        }
        return Some((parts, after));
    }
}

fn note_layout(
    line: &str,
    facts: &Facts<'_>,
    known: &HashMap<String, i64>,
    poison: &HashSet<String>,
    charmap: &[u8; 256],
    opaque: bool,
) {
    let (labels, rest) = split_labels(line);
    let eval = Eval {
        known,
        poison,
        charmap,
        opaque,
    };
    let act = if layout_top(facts.sym) {
        plan_inside(rest.trim(), &labels, facts, &eval)
    } else {
        plan_outside(rest.trim(), &labels, facts, &eval)
    };
    apply_act(facts.sym, act);
}

fn layout_top(sym: &Sym) -> bool {
    sym.stack
        .borrow()
        .last()
        .is_some_and(|frame| matches!(frame.kind, LayKind::Struct | LayKind::Union))
}

fn plan_inside(rest: &str, labels: &[String], facts: &Facts<'_>, eval: &Eval<'_>) -> LayAct {
    if rest.is_empty() {
        return if labels.is_empty() {
            LayAct::Ignore
        } else {
            LayAct::Poison
        };
    }
    if let Some(tail) = strip_word(rest, ".endstruct") {
        return LayAct::Close(LayKind::Struct, tail.is_empty() && labels.is_empty());
    }
    if let Some(tail) = strip_word(rest, ".endunion") {
        return LayAct::Close(LayKind::Union, tail.is_empty() && labels.is_empty());
    }
    if !labels.is_empty() {
        return LayAct::Poison;
    }
    if let Some(args) = strip_word(rest, ".org") {
        return plan_org(args, facts, eval);
    }
    if let Some(args) = strip_word(rest, ".struct") {
        return plan_push(LayKind::Struct, args);
    }
    if let Some(args) = strip_word(rest, ".union") {
        return plan_push(LayKind::Union, args);
    }
    if skipped_dir(rest) {
        return LayAct::Ignore;
    }
    if let Some((name, after)) = take_name(rest) {
        let after = after.trim_start();
        if after.starts_with('.') {
            return plan_field(Some(name), after, facts, eval);
        }
        if facts.macros.contains(&name.to_ascii_lowercase()) {
            return LayAct::Ignore;
        }
        return LayAct::Poison;
    }
    if rest.starts_with('.') {
        return plan_field(None, rest, facts, eval);
    }
    LayAct::Poison
}

fn plan_outside(rest: &str, labels: &[String], facts: &Facts<'_>, eval: &Eval<'_>) -> LayAct {
    if let Some(args) = strip_word(rest, ".struct") {
        return plan_push(LayKind::Struct, args);
    }
    if let Some(args) = strip_word(rest, ".union") {
        return plan_push(LayKind::Union, args);
    }
    if let Some(args) = strip_word(rest, ".proc").or_else(|| strip_word(rest, ".scope")) {
        return plan_push(LayKind::Proc, args);
    }
    if strip_word(rest, ".endproc").is_some() || strip_word(rest, ".endscope").is_some() {
        return LayAct::PopProc;
    }
    if strip_word(rest, ".endstruct").is_some() {
        return LayAct::Close(LayKind::Struct, false);
    }
    if strip_word(rest, ".endunion").is_some() {
        return LayAct::Close(LayKind::Union, false);
    }
    if let Some(args) = strip_word(rest, ".tag") {
        let Some(width) = tag_width(args, facts, eval) else {
            return LayAct::Ignore;
        };
        if labels.is_empty() {
            return LayAct::Ignore;
        }
        return LayAct::Tag(labels.to_vec(), width);
    }
    LayAct::Ignore
}

fn plan_push(kind: LayKind, args: &str) -> LayAct {
    let args = args.trim();
    if args.is_empty() {
        return LayAct::Push(kind, None, false);
    }
    if let Some((name, tail)) = take_name(args) {
        return LayAct::Push(
            kind,
            Some(name.to_ascii_lowercase()),
            !tail.trim().is_empty(),
        );
    }
    LayAct::Push(kind, None, true)
}

fn plan_org(args: &str, facts: &Facts<'_>, eval: &Eval<'_>) -> LayAct {
    let (value, rest) = eval_rest(args, eval.known, eval.poison, eval.charmap, eval.opaque, facts);
    if !rest.trim().is_empty() {
        return LayAct::Poison;
    }
    match value {
        Fold::Value(n) if n >= 0 => LayAct::Org(n),
        _ => LayAct::Poison,
    }
}

fn plan_field(
    name: Option<String>,
    directive: &str,
    facts: &Facts<'_>,
    eval: &Eval<'_>,
) -> LayAct {
    let name = name.map(|item| item.to_ascii_lowercase());
    if let Some(args) = strip_word(directive, ".res") {
        let Some(width) = fold_count(args, facts, eval, false) else {
            return LayAct::Poison;
        };
        return LayAct::Field(name, width);
    }
    if let Some((unit, args)) = unit_args(directive) {
        let Some(count) = fold_count(args, facts, eval, true) else {
            return LayAct::Poison;
        };
        let Some(width) = unit.checked_mul(count) else {
            return LayAct::Poison;
        };
        return LayAct::Field(name, width);
    }
    if let Some(args) = strip_word(directive, ".tag") {
        let Some(width) = tag_width(args, facts, eval) else {
            return LayAct::Poison;
        };
        return LayAct::Field(name, width);
    }
    LayAct::Poison
}

fn unit_args(directive: &str) -> Option<(i64, &str)> {
    if let Some(args) = strip_word(directive, ".byte").or_else(|| strip_word(directive, ".byt")) {
        return Some((1, args));
    }
    if let Some(args) = strip_word(directive, ".word")
        .or_else(|| strip_word(directive, ".addr"))
        .or_else(|| strip_word(directive, ".dbyt"))
    {
        return Some((2, args));
    }
    if let Some(args) = strip_word(directive, ".faraddr") {
        return Some((3, args));
    }
    if let Some(args) = strip_word(directive, ".dword") {
        return Some((4, args));
    }
    None
}

fn tag_width(args: &str, facts: &Facts<'_>, eval: &Eval<'_>) -> Option<i64> {
    let (parts, rest) = split_path(args)?;
    let count = fold_count(rest, facts, eval, true)?;
    let size = lookup_size(facts.sym, &parts)?;
    if size < 0 {
        return None;
    }
    size.checked_mul(count)
}

/// Empty input is one element, except `.res`, which requires a count.
fn fold_count(text: &str, facts: &Facts<'_>, eval: &Eval<'_>, empty_one: bool) -> Option<i64> {
    let text = text.trim();
    if text.is_empty() {
        return if empty_one { Some(1) } else { None };
    }
    let (value, rest) = eval_rest(text, eval.known, eval.poison, eval.charmap, eval.opaque, facts);
    if !rest.trim().is_empty() {
        return None;
    }
    match value {
        Fold::Value(n) if n >= 0 => Some(n),
        _ => None,
    }
}

fn skipped_dir(rest: &str) -> bool {
    const SKIP: &[&str] = &[
        ".endif",
        ".elseif",
        ".else",
        ".ifdef",
        ".ifndef",
        ".ifconst",
        ".ifnconst",
        ".ifref",
        ".ifnref",
        ".ifnblank",
        ".ifblank",
        ".if",
        ".endrepeat",
        ".repeat",
    ];
    SKIP.iter().any(|word| strip_word(rest, word).is_some())
}

fn apply_act(sym: &Sym, act: LayAct) {
    match act {
        LayAct::Ignore => {}
        LayAct::Poison => poison_top(sym),
        LayAct::PopProc => pop_proc(sym),
        LayAct::Close(kind, clean) => close_layout(sym, kind, clean),
        LayAct::Push(kind, name, bad) => sym.stack.borrow_mut().push(Lay {
            kind,
            name,
            offset: 0,
            sum: 0,
            maxw: 0,
            bad,
            members: Vec::new(),
        }),
        LayAct::Org(offset) => {
            if let Some(top) = sym.stack.borrow_mut().last_mut() {
                top.offset = offset;
            }
        }
        LayAct::Field(name, width) => {
            if let Some(top) = sym.stack.borrow_mut().last_mut() {
                add_field(top, name, width);
            }
        }
        LayAct::Tag(labels, width) => assign_tag(sym, &labels, width),
    }
}

fn poison_top(sym: &Sym) {
    if let Some(top) = sym.stack.borrow_mut().last_mut()
        && matches!(top.kind, LayKind::Struct | LayKind::Union)
    {
        top.bad = true;
    }
}

fn pop_proc(sym: &Sym) {
    let mut stack = sym.stack.borrow_mut();
    if stack.last().is_some_and(|frame| frame.kind == LayKind::Proc) {
        stack.pop();
        return;
    }
    if let Some(top) = stack.last_mut()
        && matches!(top.kind, LayKind::Struct | LayKind::Union)
    {
        top.bad = true;
    }
}

fn add_field(frame: &mut Lay, name: Option<String>, width: i64) {
    if width < 0 {
        frame.bad = true;
        return;
    }
    if let Some(name) = name {
        frame.members.push(Mem {
            name: name.to_ascii_lowercase(),
            size: width,
            rel: frame.offset,
        });
    }
    if frame.kind == LayKind::Union {
        frame.maxw = frame.maxw.max(width);
        return;
    }
    grant(frame, width);
}

fn grant(frame: &mut Lay, width: i64) {
    if width < 0 {
        frame.bad = true;
        return;
    }
    if frame.kind == LayKind::Union {
        frame.maxw = frame.maxw.max(width);
        return;
    }
    match frame.sum.checked_add(width) {
        Some(sum) => frame.sum = sum,
        None => frame.bad = true,
    }
    match frame.offset.checked_add(width) {
        Some(offset) => frame.offset = offset,
        None => frame.bad = true,
    }
}

fn assign_tag(sym: &Sym, labels: &[String], width: i64) {
    let scopes = {
        let stack = sym.stack.borrow();
        scope_names(&stack)
    };
    let mut sizes = sym.sizes.borrow_mut();
    for label in labels {
        sizes.insert(qualify(&scopes, &label.to_ascii_lowercase()), width);
    }
}

fn close_layout(sym: &Sym, expect: LayKind, clean: bool) {
    let published = {
        let mut stack = sym.stack.borrow_mut();
        let Some(top_kind) = stack.last().map(|frame| frame.kind) else {
            return;
        };
        if top_kind != expect {
            if let Some(top) = stack.last_mut()
                && matches!(top.kind, LayKind::Struct | LayKind::Union)
            {
                top.bad = true;
            }
            return;
        }
        let Some(mut frame) = stack.pop() else {
            return;
        };
        if !clean {
            frame.bad = true;
        }
        let bad = frame.bad;
        let size = if bad {
            -1
        } else if frame.kind == LayKind::Union {
            frame.maxw
        } else {
            frame.sum
        };
        let parent_scopes = scope_names(&stack);
        let parent_layout = stack
            .last()
            .is_some_and(|parent| matches!(parent.kind, LayKind::Struct | LayKind::Union));
        let base = stack.last().map(|parent| parent.offset).unwrap_or(0);
        if parent_layout && let Some(parent) = stack.last_mut() {
            if frame.name.is_none() {
                copy_anon(parent, &frame.members, base, bad);
            }
            grant(parent, size);
        }
        Some(Closed {
            parent_scopes,
            type_name: frame.name,
            size,
            members: frame.members,
            parent_layout,
            base,
        })
    };
    if let Some(closed) = published {
        publish_closed(sym, &closed);
    }
}

fn copy_anon(parent: &mut Lay, members: &[Mem], base: i64, bad: bool) {
    for member in members {
        let Some(rel) = base.checked_add(member.rel) else {
            parent.bad = true;
            continue;
        };
        parent.members.push(Mem {
            name: member.name.clone(),
            size: if bad { -1 } else { member.size },
            rel,
        });
    }
}

fn publish_closed(sym: &Sym, closed: &Closed) {
    let mut sizes = sym.sizes.borrow_mut();
    let mut offsets = sym.offsets.borrow_mut();
    if let Some(name) = &closed.type_name {
        let key = qualify(&closed.parent_scopes, name);
        sizes.insert(key.clone(), closed.size);
        for member in &closed.members {
            let member_key = format!("{key}::{}", member.name);
            let member_size = if closed.size < 0 { -1 } else { member.size };
            sizes.insert(member_key.clone(), member_size);
            if member_size >= 0 {
                offsets.insert(member_key, member.rel);
            }
        }
        return;
    }
    for member in &closed.members {
        let key = qualify(&closed.parent_scopes, &member.name);
        let member_size = if closed.size < 0 { -1 } else { member.size };
        sizes.insert(key.clone(), member_size);
        if member_size < 0 {
            continue;
        }
        let rel = if closed.parent_layout {
            match closed.base.checked_add(member.rel) {
                Some(rel) => rel,
                None => {
                    sizes.insert(key, -1);
                    continue;
                }
            }
        } else {
            member.rel
        };
        offsets.insert(key, rel);
    }
}

fn record_line(
    line: &str,
    defined: &mut HashSet<String>,
    sizes: Sizes<'_>,
    macros: &HashSet<String>,
    known: &HashMap<String, i64>,
    poison: &HashSet<String>,
    map: (&[u8; 256], bool, Mode),
) {
    let (charmap, opaque, mode) = map;
    if sizes.publish {
        let facts = Facts {
            defined,
            sym: sizes.sym,
            macros,
            cpu: mode.cpu,
            acc: mode.acc,
            idx: mode.idx,
            uses: None,
            record: false,
            maybe: false,
        };
        let (labels, rest) = split_labels(line);
        // `.tag` is unknown here so a label does not keep a fake size of 0.
        // The layout pass writes the struct's real size when the type is known.
        match storage_of(rest, known, poison, charmap, opaque, &facts) {
            Stor::Size(n) => {
                for name in &labels {
                    sizes
                        .sym
                        .sizes
                        .borrow_mut()
                        .insert(name.to_ascii_lowercase(), n);
                }
            }
            Stor::No => {
                for name in &labels {
                    sizes
                        .sym
                        .sizes
                        .borrow_mut()
                        .entry(name.to_ascii_lowercase())
                        .or_insert(0);
                }
            }
            Stor::Unknown => {}
        }
        note_layout(line, &facts, known, poison, charmap, opaque);
    }
    if let Some(name) = introduced_equate(line) {
        defined.insert(name.to_ascii_lowercase());
    }
}

fn storage_of(
    rest: &str,
    known: &HashMap<String, i64>,
    poison: &HashSet<String>,
    charmap: &[u8; 256],
    opaque: bool,
    facts: &Facts<'_>,
) -> Stor {
    let rest = rest.trim_start();
    if let Some(args) = strip_word(rest, ".res") {
        return res_size(args, known, poison, charmap, opaque, facts);
    }
    if let Some(args) = strip_word(rest, ".byte").or_else(|| strip_word(rest, ".byt")) {
        return item_bytes(args, 1);
    }
    if let Some(args) = strip_word(rest, ".word").or_else(|| strip_word(rest, ".dbyt")) {
        return item_bytes(args, 2);
    }
    // A `.tag` label takes the struct's size. Zero would hide that address.
    if strip_word(rest, ".tag").is_some() {
        return Stor::Unknown;
    }
    Stor::No
}

fn res_size(
    args: &str,
    known: &HashMap<String, i64>,
    poison: &HashSet<String>,
    charmap: &[u8; 256],
    opaque: bool,
    facts: &Facts<'_>,
) -> Stor {
    let (value, rest) = eval_rest(args, known, poison, charmap, opaque, facts);
    let rest = rest.trim_start();
    if !rest.is_empty() && !rest.starts_with(',') {
        return Stor::Unknown;
    }
    match value {
        Fold::Value(n) if n >= 0 => Stor::Size(n),
        _ => Stor::Unknown,
    }
}

fn item_bytes(args: &str, width: i64) -> Stor {
    let args = args.trim();
    if args.is_empty() {
        return Stor::Unknown;
    }
    let Some(items) = split_items(args) else {
        return Stor::Unknown;
    };
    if items.is_empty() {
        return Stor::Unknown;
    }
    let mut total = 0i64;
    for item in items {
        let Some(n) = one_item(item.trim(), width) else {
            return Stor::Unknown;
        };
        total = total.saturating_add(n);
    }
    Stor::Size(total)
}

fn one_item(item: &str, width: i64) -> Option<i64> {
    if item.is_empty() {
        return None;
    }
    if let Some(rest) = item.strip_prefix('"') {
        if width != 1 {
            return None;
        }
        let end = rest.find('"')?;
        if !rest[end + 1..].trim().is_empty() {
            return None;
        }
        return i64::try_from(end).ok();
    }
    Some(width)
}

fn split_items(text: &str) -> Option<Vec<&str>> {
    let bytes = text.as_bytes();
    let mut items = Vec::new();
    let mut start = 0;
    let mut i = 0;
    let mut depth = 0i32;
    let mut in_string = false;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'"' {
            in_string = !in_string;
        } else if !in_string && c == b'(' {
            depth += 1;
        } else if !in_string && c == b')' {
            depth -= 1;
            if depth < 0 {
                return None;
            }
        } else if !in_string && depth == 0 && c == b',' {
            items.push(&text[start..i]);
            start = i + 1;
        }
        i += 1;
    }
    if in_string || depth != 0 {
        return None;
    }
    items.push(&text[start..]);
    Some(items)
}

/// A `.macro` or `.mac` name counts after its `.endmacro` when that definition
/// assembles. The body is text: a `.macro` written there is not a new name.
/// `.delmacro` removes a name only when the line definitely assembles.
/// A `.define` name is not a macro for `.definedmacro`.
fn note_line(
    line: &str,
    open: &mut Vec<(String, bool)>,
    macros: &mut HashSet<String>,
    regions: &mut Regions,
    ctx: FoldCtx<'_>,
    defined: &HashSet<String>,
    sym: &Sym,
) {
    if open.is_empty() {
        let facts = Facts {
            defined,
            sym,
            macros,
            cpu: ctx.cpu,
            acc: ctx.acc,
            idx: ctx.idx,
            uses: ctx.uses,
            record: ctx.record,
            maybe: ctx.maybe,
        };
        update_region(line, regions, ctx, &facts);
    }
    let define = region_maybe(regions);
    let delete = region_sure(regions);
    note_macro(line, open, macros, define, delete);
}

fn note_macro(
    line: &str,
    open: &mut Vec<(String, bool)>,
    macros: &mut HashSet<String>,
    define: bool,
    delete: bool,
) {
    let (_, rest) = split_labels(line);
    let line = rest.trim();
    // The first `.endmacro` closes the definition. Conditionals in the body
    // are not evaluated yet.
    if !open.is_empty() {
        if endmacro_trailing(line).is_some()
            && let Some((name, keep)) = open.pop()
            && keep
        {
            macros.insert(name);
        }
        return;
    }
    if let Some((name, _, _)) = macro_header(line) {
        open.push((name.to_ascii_lowercase(), define));
        return;
    }
    if endmacro_trailing(line).is_some() {
        return;
    }
    let rest = if let Some(rest) = strip_word(line, ".delmacro") {
        rest
    } else if let Some(rest) = strip_word(line, ".delmac") {
        rest
    } else {
        return;
    };
    if delete
        && let Some((name, tail)) = take_name(rest)
        && tail.trim().is_empty()
    {
        macros.remove(&name.to_ascii_lowercase());
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Arm {
    Sure,
    Dead,
    Maybe,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Decision {
    Yes,
    No,
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Cond {
    arm: Arm,
    taken: bool,
    fuzzy: bool,
}

struct Regions {
    conds: Vec<Cond>,
    repeats: Vec<Arm>,
}

#[derive(Clone, Copy)]
struct FoldCtx<'a> {
    known: &'a HashMap<String, i64>,
    poison: &'a HashSet<String>,
    charmap: &'a [u8; 256],
    opaque: bool,
    cpu: Cpu,
    acc: i64,
    idx: i64,
    uses: Option<&'a UseSets>,
    record: bool,
    maybe: bool,
}

fn region_maybe(regions: &Regions) -> bool {
    !regions.conds.iter().any(|cond| cond.arm == Arm::Dead)
        && !regions.repeats.contains(&Arm::Dead)
}

fn region_sure(regions: &Regions) -> bool {
    regions.conds.iter().all(|cond| cond.arm == Arm::Sure)
        && regions.repeats.iter().all(|arm| *arm == Arm::Sure)
}

fn parent_dead(regions: &Regions) -> bool {
    !region_maybe(regions)
}

fn parent_sure(regions: &Regions) -> bool {
    region_sure(regions)
}

/// A dead parent stays dead. An unknown condition might run, so a macro
/// defined there counts and a `.delmacro` there does not.
fn nest_arm(parent_dead: bool, parent_sure: bool, decision: Decision) -> (Arm, bool) {
    let fuzzy = !parent_sure || decision == Decision::Unknown;
    let arm = if parent_dead || decision == Decision::No {
        Arm::Dead
    } else if decision == Decision::Yes && parent_sure {
        Arm::Sure
    } else {
        Arm::Maybe
    };
    (arm, fuzzy)
}

fn push_if(regions: &mut Regions, decision: Decision) {
    let (arm, fuzzy) = nest_arm(parent_dead(regions), parent_sure(regions), decision);
    regions.conds.push(Cond {
        arm,
        taken: arm == Arm::Sure,
        fuzzy,
    });
}

fn flip_else(top: Cond, parent_dead: bool, parent_sure: bool) -> Cond {
    if top.taken || parent_dead {
        return Cond {
            arm: Arm::Dead,
            taken: top.taken,
            fuzzy: top.fuzzy,
        };
    }
    if top.arm == Arm::Dead && !top.fuzzy && parent_sure {
        return Cond {
            arm: Arm::Sure,
            taken: true,
            fuzzy: false,
        };
    }
    Cond {
        arm: Arm::Maybe,
        taken: false,
        fuzzy: true,
    }
}

fn flip_elseif(top: Cond, parent_dead: bool, parent_sure: bool, decision: Decision) -> Cond {
    if top.taken || parent_dead {
        return Cond {
            arm: Arm::Dead,
            taken: top.taken,
            fuzzy: top.fuzzy,
        };
    }
    if top.fuzzy || top.arm == Arm::Maybe {
        let arm = if decision == Decision::No {
            Arm::Dead
        } else {
            Arm::Maybe
        };
        return Cond {
            arm,
            taken: false,
            fuzzy: true,
        };
    }
    let (arm, fuzzy) = nest_arm(false, parent_sure, decision);
    Cond {
        arm,
        taken: arm == Arm::Sure,
        fuzzy,
    }
}

fn update_region(line: &str, regions: &mut Regions, ctx: FoldCtx<'_>, facts: &Facts<'_>) {
    let (_, rest) = split_labels(line);
    let line = rest.trim();
    if strip_word(line, ".endif").is_some() {
        regions.conds.pop();
        return;
    }
    if let Some(rest) = strip_word(line, ".elseif") {
        if let Some(top) = regions.conds.pop() {
            let decision = condition_decision(rest, ctx, facts);
            let parent_dead = parent_dead(regions);
            let parent_sure = parent_sure(regions);
            regions
                .conds
                .push(flip_elseif(top, parent_dead, parent_sure, decision));
        }
        return;
    }
    if strip_word(line, ".else").is_some() {
        if let Some(top) = regions.conds.pop() {
            let parent_dead = parent_dead(regions);
            let parent_sure = parent_sure(regions);
            regions
                .conds
                .push(flip_else(top, parent_dead, parent_sure));
        }
        return;
    }
    if let Some(rest) = strip_word(line, ".ifdef") {
        push_if(regions, name_decision(rest, facts, true));
        return;
    }
    if let Some(rest) = strip_word(line, ".ifndef") {
        push_if(regions, name_decision(rest, facts, false));
        return;
    }
    if let Some(rest) = strip_word(line, ".ifconst") {
        push_if(regions, const_decision(rest, ctx, facts));
        return;
    }
    if let Some(rest) = strip_word(line, ".ifnblank") {
        push_if(regions, invert(blank_decision(rest)));
        return;
    }
    if let Some(rest) = strip_word(line, ".ifblank") {
        push_if(regions, blank_decision(rest));
        return;
    }
    if let Some(rest) = strip_word(line, ".ifnref") {
        push_if(regions, ref_decision(rest, facts, false));
        return;
    }
    if let Some(rest) = strip_word(line, ".ifref") {
        // The check does not mark the name.
        push_if(regions, ref_decision(rest, facts, true));
        return;
    }
    if let Some(rest) = strip_word(line, ".ifnconst") {
        push_if(regions, invert(const_decision(rest, ctx, facts)));
        return;
    }
    if let Some(rest) = strip_word(line, ".if") {
        push_if(regions, condition_decision(rest, ctx, facts));
        return;
    }
    if strip_word(line, ".endrepeat").is_some() {
        regions.repeats.pop();
        return;
    }
    if let Some(rest) = strip_word(line, ".repeat") {
        regions
            .repeats
            .push(nest_arm(parent_dead(regions), parent_sure(regions), repeat_decision(rest, ctx, facts)).0);
    }
}

fn condition_decision(text: &str, ctx: FoldCtx<'_>, facts: &Facts<'_>) -> Decision {
    let (value, rest) = eval_rest(
        text,
        ctx.known,
        ctx.poison,
        ctx.charmap,
        ctx.opaque,
        facts,
    );
    if !rest.is_empty() {
        return Decision::Unknown;
    }
    match value {
        Fold::Value(0) => Decision::No,
        Fold::Value(_) => Decision::Yes,
        Fold::None | Fold::Flag => Decision::Unknown,
    }
}

fn name_decision(rest: &str, facts: &Facts<'_>, want: bool) -> Decision {
    let Some((name, tail)) = take_name(rest.trim()) else {
        return Decision::Unknown;
    };
    if !tail.trim().is_empty() {
        return Decision::Unknown;
    }
    let found = facts.defined.contains(&name.to_ascii_lowercase());
    if found == want {
        Decision::Yes
    } else {
        Decision::No
    }
}

fn ref_decision(rest: &str, facts: &Facts<'_>, want: bool) -> Decision {
    let Some((name, tail)) = take_name(rest.trim()) else {
        return Decision::Unknown;
    };
    if !tail.trim().is_empty() {
        return Decision::Unknown;
    }
    let key = name.to_ascii_lowercase();
    let Some(uses) = facts.uses else {
        return Decision::Unknown;
    };
    if uses.used.borrow().contains(&key) {
        return if want { Decision::Yes } else { Decision::No };
    }
    if uses.unsure.borrow().contains(&key) {
        return Decision::Unknown;
    }
    if want { Decision::No } else { Decision::Yes }
}

fn const_decision(rest: &str, ctx: FoldCtx<'_>, facts: &Facts<'_>) -> Decision {
    let Some((name, tail)) = take_name(rest.trim()) else {
        return Decision::Unknown;
    };
    if !tail.trim().is_empty() {
        return Decision::Unknown;
    }
    let key = name.to_ascii_lowercase();
    if ctx.poison.contains(&key) {
        return Decision::Unknown;
    }
    if ctx.known.contains_key(&key) {
        return Decision::Yes;
    }
    if facts.defined.contains(&key) {
        return Decision::No;
    }
    Decision::Unknown
}

fn blank_decision(rest: &str) -> Decision {
    if rest.trim().is_empty() {
        Decision::Yes
    } else {
        Decision::No
    }
}

fn invert(decision: Decision) -> Decision {
    match decision {
        Decision::Yes => Decision::No,
        Decision::No => Decision::Yes,
        Decision::Unknown => Decision::Unknown,
    }
}

fn repeat_decision(rest: &str, ctx: FoldCtx<'_>, facts: &Facts<'_>) -> Decision {
    let (count_src, _, bad) = split_repeat(rest);
    if bad || count_src.is_empty() {
        return Decision::Unknown;
    }
    let (value, leftover) = eval_rest(
        &count_src,
        ctx.known,
        ctx.poison,
        ctx.charmap,
        ctx.opaque,
        facts,
    );
    match value {
        Fold::Value(0) if leftover.is_empty() => Decision::No,
        Fold::Value(n) if leftover.is_empty() && (1..=REPEAT_CAP).contains(&n) => Decision::Yes,
        _ => Decision::Unknown,
    }
}

fn const_env(steps: &[Step]) -> ConstEnv {
    let sym = Sym::new();
    const_env_from(
        steps,
        &HashMap::new(),
        &HashSet::new(),
        &HashSet::new(),
        &sym,
        &HashSet::new(),
        Start::stock(),
    )
}

fn const_env_from(
    steps: &[Step],
    seed: &HashMap<String, i64>,
    seed_poison: &HashSet<String>,
    seed_defined: &HashSet<String>,
    seed_sym: &Sym,
    seed_macros: &HashSet<String>,
    start: Start,
) -> ConstEnv {
    let lines: Vec<&str> = steps.iter().map(|step| step.lower.as_str()).collect();
    let mut resolved = seed.clone();
    let mut poison = seed_poison.clone();
    let mut counts: HashMap<String, u32> = HashMap::new();
    let mut done = vec![false; lines.len()];
    for _ in 0..64 {
        let mut changed = false;
        let mut sequential = HashMap::new();
        let mut defined = seed_defined.clone();
        // Replay sizes from the seed. The body does not write back into it.
        let sym = seed_sym.snapshot();
        let mut macros = seed_macros.clone();
        let mut open = Vec::new();
        let mut regions = Regions {
            conds: Vec::new(),
            repeats: Vec::new(),
        };
        let mut charmap = identity_map();
        let mut opaque = false;
        // Each pass replays the file from the CPU active at the start.
        // A macro body starts at the caller's CPU, not always at 6502.
        let cpu = Cell::new(start.cpu);
        let width = Width::from_start(start);
        // Uses replay from the top of each pass. An equate folded on this
        // pass sees only the operands above it.
        let use_sets = UseSets::new();
        for (i, line) in lines.iter().enumerate() {
            // A label on this line is defined for the rest of the line.
            // Its size, and an equate on this line, wait until the next line.
            bind_labels(line, &mut defined);
            sync_cpu(line, &cpu, !open.is_empty(), &regions);
            sync_width(line, &cpu, &width, !open.is_empty(), &regions);
            let (record, maybe) = line_mode(!open.is_empty(), &regions);
            let before = use_sets.snapshot();
            let update = {
                let facts = Facts {
                    defined: &defined,
                    sym: &sym,
                    macros: &macros,
                    cpu: cpu.get(),
                    acc: width.acc.get(),
                    idx: width.idx.get(),
                    uses: Some(&use_sets),
                    record,
                    maybe,
                };
                if !done[i] {
                    let found = equate_line(line, &resolved, &poison, &charmap, opaque, &facts);
                    if note_equate(found, &mut done[i], &mut resolved, &mut poison, &mut counts)
                    {
                        changed = true;
                    }
                    // The second parse must see the same uses as the first.
                    // Keeping both would turn `.referenced(foo)+foo` into 2.
                    use_sets.restore(&before);
                }
                // Charmap indexes see only names defined earlier in the file.
                // ca65 rejects a forward constant in `.charmap`.
                if let Equate::Set(name, value) =
                    equate_line(line, &resolved, &poison, &charmap, opaque, &facts)
                    && !poison.contains(&name)
                    && resolved.get(&name) == Some(&value)
                {
                    sequential.insert(name, value);
                }
                let folds_rhs = introduced_equate(line).is_some() || define_line(line);
                if record && !folds_rhs && !reparsed_condition(line) {
                    let _ = coprocessor_parts(
                        line,
                        &sequential,
                        &poison,
                        &charmap,
                        opaque,
                        &facts,
                    );
                }
                let charm = Facts {
                    defined: &defined,
                    sym: &sym,
                    macros: &macros,
                    cpu: cpu.get(),
                    acc: width.acc.get(),
                    idx: width.idx.get(),
                    uses: Some(&use_sets),
                    record: false,
                    maybe: false,
                };
                charmap_update(line, &sequential, &poison, &charmap, opaque, &charm)
            };
            apply_charmap(update, &mut charmap, &mut opaque);
            record_line(
                line,
                &mut defined,
                Sizes {
                    sym: &sym,
                    publish: layout_publish(open.is_empty(), &regions),
                },
                &macros,
                &sequential,
                &poison,
                (&charmap, opaque, mode_now(&cpu, &width)),
            );
            // `.if` and `.repeat` record once, in the region update.
            if reparsed_condition(line) && record {
                use_sets.restore(&before);
            }
            note_line(
                line,
                &mut open,
                &mut macros,
                &mut regions,
                FoldCtx {
                    known: &sequential,
                    poison: &poison,
                    charmap: &charmap,
                    opaque,
                    cpu: cpu.get(),
                    acc: width.acc.get(),
                    idx: width.idx.get(),
                    uses: Some(&use_sets),
                    record,
                    maybe,
                },
                &defined,
                &sym,
            );
        }
        if !changed {
            break;
        }
    }
    for name in &poison {
        resolved.remove(name);
    }
    ConstEnv {
        known: resolved,
        poison,
    }
}

/// Returns whether the published value set changed.
fn note_equate(
    found: Equate,
    done: &mut bool,
    resolved: &mut HashMap<String, i64>,
    poison: &mut HashSet<String>,
    counts: &mut HashMap<String, u32>,
) -> bool {
    match found {
        Equate::No => {
            *done = true;
            false
        }
        Equate::Later => false,
        Equate::Undef(name) | Equate::Bad(name) => {
            *done = true;
            resolved.remove(&name);
            poison.insert(name)
        }
        Equate::Set(name, value) => {
            *done = true;
            let n = counts.entry(name.clone()).or_insert(0);
            *n += 1;
            if *n > 1 || poison.contains(&name) {
                resolved.remove(&name);
                poison.insert(name)
            } else if resolved.get(&name) != Some(&value) {
                resolved.insert(name, value);
                true
            } else {
                false
            }
        }
    }
}

enum Equate {
    No,
    Later,
    Undef(String),
    /// The right-hand side is not a pure literal yet.
    Bad(String),
    Set(String, i64),
}

fn equate_line(
    line: &str,
    known: &HashMap<String, i64>,
    poison: &HashSet<String>,
    charmap: &[u8; 256],
    charmap_opaque: bool,
    facts: &Facts<'_>,
) -> Equate {
    let line = line.trim();
    if let Some(rest) = strip_word(line, ".undef") {
        let Some((name, _)) = take_name(rest) else {
            return Equate::No;
        };
        return Equate::Undef(name);
    }
    let (rest, define) = if let Some(rest) = strip_word(line, ".define") {
        (rest, true)
    } else {
        (line, false)
    };
    let Some((name, after)) = take_name(rest) else {
        return Equate::No;
    };
    let after = after.trim_start();
    let rhs = if let Some(rhs) = after.strip_prefix(":=") {
        rhs
    } else if let Some(rhs) = strip_word(after, ".set") {
        rhs
    } else if let Some(rhs) = after.strip_prefix('=') {
        rhs
    } else if define {
        after
    } else {
        return Equate::No;
    };
    let rhs = rhs.trim();
    if rhs.is_empty() {
        return Equate::Later;
    }
    let (value, rest) = eval_rest(rhs, known, poison, charmap, charmap_opaque, facts);
    match value {
        Fold::Flag => Equate::Bad(name),
        Fold::Value(value) if rest.is_empty() => Equate::Set(name, value),
        _ => Equate::Later,
    }
}

fn eval_rest<'a>(
    text: &'a str,
    known: &'a HashMap<String, i64>,
    poison: &'a HashSet<String>,
    charmap: &'a [u8; 256],
    charmap_opaque: bool,
    facts: &'a Facts<'a>,
) -> (Fold, &'a str) {
    let mut parser = Parser {
        text,
        at: 0,
        known,
        poison,
        charmap,
        charmap_opaque,
        facts,
        note_names: true,
        note_unknown: true,
    };
    let value = parse_expr(&mut parser, 0);
    parser.skip_ws();
    (value, parser.rest())
}

fn charmap_update(
    line: &str,
    known: &HashMap<String, i64>,
    poison: &HashSet<String>,
    charmap: &[u8; 256],
    charmap_opaque: bool,
    facts: &Facts<'_>,
) -> Charmap {
    let Some(rest) = strip_word(line.trim(), ".charmap") else {
        return Charmap::No;
    };
    if charmap_opaque {
        return Charmap::Opaque;
    }
    let (index, after) = eval_rest(rest, known, poison, charmap, false, facts);
    let Some(after) = after.trim_start().strip_prefix(',') else {
        return Charmap::Opaque;
    };
    let (value, after) = eval_rest(after, known, poison, charmap, false, facts);
    if !after.trim().is_empty() {
        return Charmap::Opaque;
    }
    match (index, value) {
        (Fold::Value(index), Fold::Value(value))
            if (0..=255).contains(&index) && (0..=255).contains(&value) =>
        {
            Charmap::Set(index as usize, value as u8)
        }
        _ => Charmap::Opaque,
    }
}

/// Which lines of one snippet the coprocessor rule rejects.
#[cfg(test)]
#[cfg_attr(not(unix), allow(dead_code))]
fn r4_by_line(text: &str) -> Vec<bool> {
    let steps: Vec<Step> = text
        .lines()
        .enumerate()
        .map(|(idx, line)| Step {
            report: Some(idx + 1),
            lower: lower_code(&code_portion(line)),
        })
        .collect();
    r4_hits(&steps)
}

fn strip_word<'a>(line: &'a str, word: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(word)?;
    let boundary = rest
        .chars()
        .next()
        .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_');
    if !boundary {
        return None;
    }
    Some(rest.trim_start())
}

fn take_name(text: &str) -> Option<(String, &str)> {
    let bytes = text.as_bytes();
    if bytes.is_empty() || !(bytes[0].is_ascii_alphabetic() || bytes[0] == b'_') {
        return None;
    }
    let mut n = 1;
    while n < bytes.len() && (bytes[n].is_ascii_alphanumeric() || bytes[n] == b'_') {
        n += 1;
    }
    Some((text[..n].to_string(), &text[n..]))
}

/// Lowercase a code line, but keep a character constant's byte and the
/// bytes inside a string. `'A'+$34BE` is `$34FF`. `.strat("A", 0)` is `$41`.
/// Lowercasing either one would move a sum near the top of the window out.
fn lower_code(code: &str) -> String {
    let bytes = code.as_bytes();
    let mut out = String::with_capacity(code.len());
    let mut i = 0;
    let mut in_string = false;
    while i < bytes.len() {
        let ch = code[i..].chars().next().unwrap_or('\u{FFFD}');
        if ch == '"' {
            in_string = !in_string;
            out.push(ch);
            i += 1;
            continue;
        }
        // A string byte is a value. `.strat("A", 0)` is `$41`. Lowercasing
        // the letter first would move a sum near the top of the window out.
        if in_string {
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        if !in_string
            && ch == '\''
            && i + 2 < bytes.len()
            && bytes[i + 1].is_ascii()
            && bytes[i + 1] != b'\''
            && bytes[i + 2] == b'\''
        {
            out.push_str(&code[i..i + 3]);
            i += 3;
            continue;
        }
        out.push(ch.to_ascii_lowercase());
        i += ch.len_utf8();
    }
    out
}

fn code_portion(line: &str) -> String {
    let mut out = String::new();
    let mut in_string = false;
    for ch in line.chars() {
        if ch == '"' {
            in_string = !in_string;
            out.push(ch);
            continue;
        }
        if ch == ';' && !in_string {
            break;
        }
        out.push(ch);
    }
    out
}

/// Suffix after the last dot, in lower case. A control character does not
/// start a new suffix: `weights.bin` followed by a newline is still `bin`.
/// Trailing spaces and dots are removed first, so `weights.bin ` and
/// `weights.bin.` are still `bin`.
pub(crate) fn extension_key(rel: &str) -> String {
    let name = Path::new(rel)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(rel);
    let name = name.trim_end_matches(|c: char| c.is_whitespace() || c == '.');
    let ext = name.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
    let head = ext.split(|c: char| c.is_control()).next().unwrap_or("");
    head.to_ascii_lowercase()
}

pub fn forbidden_tracked(rel: &str) -> bool {
    let ext = extension_key(rel);
    matches!(
        ext.as_str(),
        "bin"
            | "pt"
            | "gguf"
            | "safetensors"
            | "nes"
            | "fds"
            | "rom"
            | "unf"
            | "dsk"
            | "sav"
            | "sfc"
            | "smc"
            | "gb"
            | "gbc"
            | "ppm"
    )
}

fn format_violations(items: &[Violation]) -> String {
    let shown: Vec<String> = items
        .iter()
        .take(50)
        .map(|v| format!("{}:{} {} {}", v.path, v.line, v.rule, v.detail))
        .collect();
    format!(
        "audit failed with {} violation(s):\n  {}",
        items.len(),
        shown.join("\n  ")
    )
}

fn count_sources(repo: &Path) -> Result<usize, String> {
    let mut n = 0;
    for dir in [repo.join("src"), repo.join("examples"), repo.join("tools/audit")] {
        if !dir.exists() { continue; }
        let mut files = Vec::new();
        walk(&dir, &mut files, 0)?;
        n += files.len();
    }
    Ok(n)
}

fn assemble_auditor(repo: &Path) -> Result<(), String> {
    let ca65 = find_tool("ca65")?;
    let src = repo.join("tools/audit/auditor.s");
    let temp = crate::scratch::Scratch::new("auditor")?;
    let obj = temp.path().join("auditor.o");
    let out = Command::new(&ca65)
        .arg("--cpu")
        .arg("65816")
        .arg("-o")
        .arg(&obj)
        .arg(&src)
        .output()
        .map_err(|e| format!("spawn ca65: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("auditor.s failed to assemble:\n{err}"));
    }
    Ok(())
}

pub fn find_tool(name: &str) -> Result<PathBuf, String> {
    let env_key = name.to_ascii_uppercase();
    if let Some(explicit) = std::env::var_os(&env_key) {
        let p = PathBuf::from(&explicit);
        if p.is_file() {
            return Ok(p);
        }
        return Err(format!("{env_key}={} is not a file", p.display()));
    }
    // Windows executables carry a suffix; on Unix EXE_SUFFIX is empty.
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join(&file);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    if let Some(home) = crate::hostpath::home_dir() {
        let candidate = home.join(".local/cc65/bin").join(&file);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    Err(format!(
        "cannot find {name}. Install cc65 V2.19, or set {env_key}, or put it on PATH"
    ))
}

fn planted_self_test() -> Result<String, String> {
    let temp = crate::scratch::Scratch::new("planted")?;
    let dir = temp.path();
    fs::create_dir_all(dir.join("src")).map_err(|e| e.to_string())?;
    fs::write(dir.join("src/bad.c"), "int main(void){return 0;}\n").map_err(|e| e.to_string())?;
    fs::write(dir.join("src/import.s"), ".p816\n.import _printf\n").map_err(|e| e.to_string())?;
    fs::write(dir.join("src/incbin.s"), ".p816\n.incbin \"weights.bin\"\n")
        .map_err(|e| e.to_string())?;
    fs::write(dir.join("src/gsu.s"), ".p816\nlda $3000\n").map_err(|e| e.to_string())?;
    fs::write(
        dir.join("src/comment.s"),
        ".p816\nlda $2134 ; $3000 is mentioned only here\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(dir.join("src/plain.s"), "lda $2134\n").map_err(|e| e.to_string())?;

    let mut found = Vec::new();
    audit_tree(&dir.join("src"), &mut found)?;

    let rules: Vec<&str> = found.iter().map(|v| v.rule).collect();
    for (rule, name) in [
        ("R1", "non-assembly source"),
        ("R2", "runtime import"),
        ("R3", "incbin outside tables"),
        ("R4", "coprocessor operand"),
        ("R6", "missing .p816"),
    ] {
        if !rules.contains(&rule) {
            return Err(format!("planted self-test missed {rule} ({name})"));
        }
    }
    if found
        .iter()
        .any(|v| v.rule == "R4" && v.path.ends_with("comment.s"))
    {
        return Err("planted self-test flagged a coprocessor address inside a comment".to_string());
    }
    if !forbidden_tracked("build/game.sfc") || forbidden_tracked("src/rom_blank.s") {
        return Err("R5 extension check drifted".to_string());
    }
    Ok(format!(
        "planted self-test caught {} violations",
        found.len()
    ))
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>, depth: u32) -> Result<(), String> {
    if depth > 8 {
        return Err(format!("source tree too deep at {}", dir.display()));
    }
    let entries = fs::read_dir(dir).map_err(|e| format!("read {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| format!("metadata: {e}"))?;
        // Record the link and do not follow it. scan_file rejects it.
        if meta.file_type().is_symlink() {
            out.push(path);
            continue;
        }
        if meta.is_dir() {
            walk(&path, out, depth + 1)?;
        } else {
            // A fifo, socket, or device is recorded too. scan_file rejects
            // it without opening it.
            out.push(path);
        }
    }
    Ok(())
}

fn ext_of(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Paths git would show, as raw names. The default listing quotes a newline
/// or a non-UTF-8 byte, and that quoted text is not the file, so a weight or
/// a policy hit inside it would be skipped. `-z` keeps one record per name.
pub(crate) fn git_visible(repo: &Path) -> Result<Vec<String>, String> {
    // A checkout's own config must not run a command while it is listed.
    let out = Command::new("git")
        .args(["-c", "core.fsmonitor=false", "-c", "core.untrackedCache=false"])
        .arg("-C")
        .arg(repo)
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .output()
        .map_err(|e| format!("git ls-files: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git ls-files failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let mut files = Vec::new();
    for raw in out.stdout.split(|b| *b == 0) {
        if raw.is_empty() {
            continue;
        }
        let rel = std::str::from_utf8(raw).map_err(|_| {
            "git ls-files returned a name that is not UTF-8".to_string()
        })?;
        if !stays_in_repo(rel) {
            return Err(format!(
                "git ls-files returned a path outside the repo: {rel:?}"
            ));
        }
        files.push(rel.to_string());
    }
    Ok(files)
}

fn stays_in_repo(rel: &str) -> bool {
    let path = Path::new(rel);
    if rel.is_empty() || path.is_absolute() {
        return false;
    }
    path.components().all(|c| {
        matches!(
            c,
            std::path::Component::Normal(_) | std::path::Component::CurDir
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comment_stripping_and_addresses() {
        assert_eq!(code_portion("lda $10 ; $3000"), "lda $10 ");
        assert!(!coprocessor_operand("lda $2134"));
        assert!(coprocessor_operand("lda $3000"));
        assert!(coprocessor_operand("lda $03000"));
        assert!(coprocessor_operand("lda $003000"));
        assert!(coprocessor_operand("lda $00003000"));
        assert!(coprocessor_operand("lda $30_00"));
        assert!(coprocessor_operand("lda 12288"));
        assert!(coprocessor_operand("lda %0011000000000000"));
        assert!(coprocessor_operand("lda $2fff+1"));
        assert!(coprocessor_operand("lda $2fff + 1"));
        assert!(coprocessor_operand("lda $21ff+1"));
        assert!(coprocessor_operand("lda $2200"));
        assert!(coprocessor_operand("lda $02200"));
        assert!(coprocessor_operand("lda $2ffe+1+1"));
        assert!(coprocessor_operand("lda $2ffe + 1 + 1"));
        assert!(coprocessor_operand("lda $3002-1-1"));
        assert!(coprocessor_operand("lda $1800<<1"));
        assert!(coprocessor_operand("lda $1800*2"));
        assert!(coprocessor_operand("lda $6000/2"));
        assert!(coprocessor_operand("lda $c000>>2"));
        assert!(coprocessor_operand("lda $2ffe--2"));
        assert!(coprocessor_operand("lda $2fff++1"));
        assert!(coprocessor_operand("lda $2fff+(1)"));
        assert!(coprocessor_operand("lda $2fff+(2-1)"));
        assert!(coprocessor_operand("lda 12_288"));
        assert!(coprocessor_operand("lda %0011_0000_0000_0000"));
        assert!(coprocessor_operand("lda $1000+$1000<<1"));
        assert!(coprocessor_operand("lda $1000<<1+$1000"));
        assert!(coprocessor_operand("lda 1000+100*112+88"));
        assert!(coprocessor_operand("lda $2000|$1000"));
        assert!(coprocessor_operand("lda $2000^$1000"));
        assert!(coprocessor_operand("lda ~$cfff&$ffff"));
        assert!(coprocessor_operand("lda .bitnot $cfff & $ffff"));
        assert!(coprocessor_operand("lda $1800 .shl 1"));
        assert!(coprocessor_operand("lda 2*6144"));
        assert!(coprocessor_operand("lda $8000 .mod $5000"));
        assert!(coprocessor_operand("lda >$013000<<8"));
        assert!(coprocessor_operand("lda <$000130<<8"));
        assert!(coprocessor_operand("lda ^$300000<<8"));
        assert!(coprocessor_operand("lda .lobyte($000130)<<8"));
        assert!(coprocessor_operand("lda .hibyte($013000)<<8"));
        assert!(coprocessor_operand("lda .bankbyte($300000)<<8"));
        assert!(coprocessor_operand("lda >$013000 << 8 | $00"));
        assert!(coprocessor_operand("lda '0'<<8"));
        assert!(coprocessor_operand("lda '0' << 8"));
        assert!(coprocessor_operand("lda '0'*256"));
        assert!(coprocessor_operand(&lower_code("lda 'A'+$34BE")));
        assert!(!coprocessor_operand("lda '0'"));
        assert!(!coprocessor_operand(".byte '5', 'a'"));
        assert!(!coprocessor_operand("don't"));
        assert_eq!(
            lower_code(".INCLUDE \"Tables/W.BIN\""),
            ".include \"Tables/W.BIN\""
        );
        assert!(coprocessor_operand("lda $2800+$0800"));
        assert!(coprocessor_operand("lda $3500-1"));
        assert!(!coprocessor_operand("lda $7e3000"));
        assert!(!coprocessor_operand("lda $7e_3000"));
        assert!(!coprocessor_operand("lda 77824"));
        assert!(!coprocessor_operand("lda $3100&$ff"));
        assert!(!coprocessor_operand("stz vmadd+1"));
        assert!(!coprocessor_operand("lda $1d+1"));
        assert!(!coprocessor_operand(".res 21 - (* - title), $20"));
        assert!(!coprocessor_operand(".byte (i * 17 + 3) & 255"));
        assert!(!coprocessor_operand(".byte \"<unk>\""));
        assert!(!coprocessor_operand(".byte \"</s>\""));
        assert!(coprocessor_operand("lda $2fff+(2 .and 3)"));
        assert!(coprocessor_operand("lda $2fff+(0=0)"));
        assert!(coprocessor_operand("lda $2fff+(.not 0)"));
        assert!(coprocessor_operand("lda $2fff+(1 .or 0)"));
        assert!(coprocessor_operand("lda $2fff+(1 .xor 0)"));
        assert!(coprocessor_operand("lda $2fff+(1<>0)"));
        assert!(coprocessor_operand("lda $2fff+(2&&3)"));
        assert!(coprocessor_operand("lda $2fff+(0||1)"));
        assert!(coprocessor_operand("lda $2fff+(1 .or 1 .and 0)"));
        assert!(coprocessor_operand("lda $2fff+(2<3=1)"));
        assert!(coprocessor_operand("lda $2fff+(-1<1)"));
        assert!(!coprocessor_operand("lda $2fff+(0 .and 1)"));
        assert!(!coprocessor_operand("lda $2fff+(1 .xor 1)"));
        assert!(!coprocessor_operand("lda $2fff+(.not 5)"));
        assert!(!coprocessor_operand("lda $2fff+(1=0)"));
        assert!(!coprocessor_operand("lda $2fff+($ffffffff<1)"));
        assert!(!coprocessor_operand("lda $3000 && 0"));
        assert!(coprocessor_operand("lda $10 || $3000"));
        assert!(coprocessor_operand("lda .hiword($30000000)"));
        assert!(coprocessor_operand("lda .loword($123000)"));
        assert!(coprocessor_operand("lda .hiword($22000000)"));
        assert!(coprocessor_operand("lda $2fff+.tcount(foo)"));
        assert!(coprocessor_operand("lda $2ffe+.tcount(1+2)"));
        assert!(coprocessor_operand("lda $2fff+.blank()"));
        assert!(coprocessor_operand("lda $2fff+.blank({})"));
        assert!(coprocessor_operand("lda $2fff+.const(1+2)"));
        assert!(coprocessor_operand("lda $2ffe+.strlen(\"ab\")"));
        assert!(coprocessor_operand("lda $2fff+.strat(\"a\", 0)"));
        assert!(coprocessor_operand(&lower_code("lda $34a0+.strat(\"A\", 0)")));
        assert!(coprocessor_operand("lda $2fff+.left(1, {1})"));
        assert!(coprocessor_operand("lda $2ffe+.left(3, {1+1})"));
        assert!(coprocessor_operand("lda $2fff+.right(1, {0+1})"));
        assert!(coprocessor_operand("lda $2ffd+.mid(0, 3, {1+2})"));
        assert!(coprocessor_operand("lda $2ffe+.left(4, {.strlen(\"ab\")})"));
        assert!(coprocessor_operand("lda $2ffd+.strlen(.concat(\"ab\",\"c\"))"));
        assert!(!coprocessor_operand("lda $10+.strlen(.concat(\"ab\",\"c\"))"));
        assert!(coprocessor_operand("lda $2fff+.match(1, 2)"));
        assert!(coprocessor_operand("lda $2fff+.xmatch($10, 16)"));
        assert!(coprocessor_operand(
            "lda $2fff+.xmatch(.concat(\"a\",\"b\"), \"ab\")"
        ));
        assert!(coprocessor_operand("lda $2fff+.xmatch(.left(1,{1}), 1)"));
        assert!(coprocessor_operand(
            "lda $2fff+.xmatch(1+.left(1,{0}), {1+0})"
        ));
        assert!(coprocessor_operand(
            "lda $2fff+.xmatch(.ident(\"foo\"), foo)"
        ));
        assert!(coprocessor_operand("lda $10+.match(1)"));
        assert!(!coprocessor_operand("lda $2fff+.xmatch($10, $11)"));
        assert!(!coprocessor_operand("lda $2ffe+.xmatch($10, 16)"));
        assert!(!coprocessor_operand(
            "lda $2fff+.xmatch(.concat(\"a\",\"b\"), \"zz\")"
        ));
        assert!(!coprocessor_operand("lda $2fff+.match(1, 2, 3)"));
        assert!(!coprocessor_operand("lda .match(1, \"a\")"));
        assert!(!coprocessor_operand(
            "lda $2fff+.xmatch(.strlen(\"ab\"), 2)"
        ));
        assert!(!coprocessor_operand(
            "lda $2fff+.xmatch(.hiword($10000), 1)"
        ));
        assert!(coprocessor_operand("lda $2fff+.max(1, 1)"));
        assert!(coprocessor_operand("lda $2fff+.min(1, 2)"));
        assert!(coprocessor_operand("lda $3003+.max(-1, -3)"));
        assert!(coprocessor_operand("lda $3010+.min(-1, -8)"));
        assert!(coprocessor_operand("lda $2fff+.max(.min(4, 9), 2)"));
        assert!(coprocessor_operand("lda $2fff+.max ( 1 , 1 )"));
        assert!(coprocessor_operand("lda $10+.max(1)"));
        assert!(coprocessor_operand("lda $2fff+.max(1, later)"));
        assert!(coprocessor_operand("lda $2ffe+.strlen(.string(16))"));
        assert!(coprocessor_operand("lda $2ffe+.strlen(.string(-1))"));
        assert!(coprocessor_operand("lda $2ffb+.strlen(.string(10000))"));
        assert!(coprocessor_operand("lda $2fff+.strlen(.string(1+1))"));
        assert!(coprocessor_operand("lda $2ff6+.strlen(.string($ffffffff))"));
        assert!(coprocessor_operand(
            "lda $2fff+.xmatch(.string(16), \"16\")"
        ));
        assert!(coprocessor_operand(
            "lda $2fff+.xmatch(.string($10), \"16\")"
        ));
        assert!(coprocessor_operand(
            "lda $2fff+.xmatch(.string(007), \"7\")"
        ));
        assert!(coprocessor_operand(
            "lda $2fff+.xmatch(.string(-1), \"-1\")"
        ));
        assert!(coprocessor_operand(
            "lda $2fff+.xmatch(.concat(.string(1), .string(6)), \"16\")"
        ));
        assert!(coprocessor_operand(
            "lda $2fff+.xmatch(.left(1,{.string(16)}), \"16\")"
        ));
        assert!(coprocessor_operand(
            "lda $2fff+.xmatch(.string(.hiword($10000)), \"1\")"
        ));
        assert!(!coprocessor_operand("lda $2ffe+.max(1, 1)"));
        assert!(!coprocessor_operand("lda $2fff+.max(0, 0)"));
        assert!(!coprocessor_operand("lda $10+.max(1, 2)"));
        assert!(!coprocessor_operand("lda $10+.strlen(.string(16))"));
        assert!(!coprocessor_operand(
            "lda $2ff5+.strlen(.string($ffffffff))"
        ));
        assert!(!coprocessor_operand(
            "lda $2fff+.xmatch(.string(16), \"10\")"
        ));
        assert!(!coprocessor_operand(
            "lda $2ffe+.xmatch(.string($10), \"16\")"
        ));
        assert!(!coprocessor_operand(
            "lda $2fff+.xmatch(.string(007), \"007\")"
        ));
        assert!(!coprocessor_operand("lda .max($10, 15)"));
        assert!(!coprocessor_operand("lda .min($10, 15)"));
        assert!(MNEM_6502.is_sorted());
        assert!(MNEM_816.is_sorted());
        assert!(!MNEM_6502.contains(&"adc"));
        assert!(!MNEM_816.contains(&"adc"));
        assert!(!MNEM_6502.contains(&"stz"));
        assert!(MNEM_816.contains(&"tas"));
        assert!(MNEM_816.contains(&"stz"));
        assert_eq!(MNEM_6502.len(), 55);
        assert_eq!(MNEM_816.len(), 92);
        assert!(coprocessor_operand("lda $2fff+.ismnemonic(lda)"));
        assert!(coprocessor_operand("lda $2fff+.ismnem(lda)"));
        assert!(coprocessor_operand("lda $10+.ismnemonic(1)"));
        assert!(!coprocessor_operand("lda $2ffe+.ismnemonic(lda)"));
        assert!(!coprocessor_operand("lda $2fff+.ismnemonic(stz)"));
        assert!(!coprocessor_operand("lda $2fff+.ismnemonic(adc)"));
        assert!(!coprocessor_operand("lda $2fff+.ismnemonic(nope)"));
        assert!(!coprocessor_operand("lda $2fff+.ismnemonic(tas)"));
        assert!(!coprocessor_operand("lda $2fff+.referenced(foo)"));
        assert!(!coprocessor_operand("lda $2fff+.ref(foo)"));
        assert!(coprocessor_operand("lda $10+.referenced(1)"));
        assert!(!coprocessor_operand("lda .hiword($02200000)"));
        assert!(!coprocessor_operand("lda $2ffc+.strlen(\"ab\")"));
        assert!(!coprocessor_operand("lda .strat(\"ab\", 0)"));
        assert!(!coprocessor_operand(&lower_code("lda $10+.strat(\"A\", 0)")));
        assert!(!coprocessor_operand("lda $2fff+.left(1, {0})"));
        assert!(!coprocessor_operand("lda .loword($1234)"));
        assert!(!coprocessor_operand("lda $2fff+.blank(1)"));
        assert!(!coprocessor_operand("lda $2ffc+.tcount(1+2)"));
        assert!(!coprocessor_operand("lda $2fff+.const(bar)"));
        assert!(!coprocessor_operand(
            ".assert * < $ffc0, error, \"attn bench overflowed the header\""
        ));
        assert!(matches!(
            directive_path(".incbin \"tables/w.bin\"", ".incbin"),
            Some(PathArg::Quoted(path)) if path == "tables/w.bin"
        ));
    }

    #[test]
    #[cfg(unix)] // symlinks, FIFOs or raw OsStr bytes
    fn a_literal_name_cannot_hide_the_window() {
        let hit = |text: &str| r4_by_line(text).into_iter().any(|line| line);
        assert!(hit("base = $2fff\naddr = base+1\nlda addr"));
        assert!(hit(".define base $2fff\nlda base+1"));
        assert!(hit("lda addr\naddr = base+1\nbase = $2fff"));
        assert!(hit("a = $2fff\na = a+1\nlda a"));
        assert!(hit("base .set $2fff\nlda base+1"));
        assert!(hit("base .set $2fff\naddr .set base+1\nlda addr"));
        assert!(hit(
            "base .set $2fff\nlda base+1\nbase .set $10\nlda base+1"
        ));
        assert!(hit(
            ".define base $2fff\nlda base+1\n.undef base\n.define base $10\nlda base+1"
        ));
        assert!(hit(".charmap 'A', $30\nlda 'A'<<8"));
        assert!(hit(".charmap 'A', $30\n.define sh 'A'\nlda sh<<8"));
        assert!(hit(".charmap 'A', $30\nsh .set 'A'<<8\nlda sh"));
        let before = r4_by_line("lda 'A'<<8\n.charmap 'A', $30\nlda 'A'<<8");
        assert!(!before[0], "{before:?}");
        assert!(before[2], "{before:?}");
        let replaced = r4_by_line(".charmap $41, $30\nlda 'A'<<8\n.charmap $41, $01\nlda 'A'<<8");
        assert!(replaced[1], "{replaced:?}");
        assert!(!replaced[3], "{replaced:?}");
        assert!(hit("base = $2fff\n.repeat 2, i\nlda base+i\n.endrepeat"));
        assert!(hit(
            "base = $2ffe\n.repeat 2, i\n.repeat 2, j\nlda base+i+j\n.endrepeat\n.endrepeat"
        ));
        assert!(hit("base = $2fff\n.repeat 4097, i\nlda base+i\n.endrepeat"));
        assert!(!hit(".repeat 4, i\n.byte (i * 17 + 3) & 255\n.endrepeat"));
        assert!(!hit(
            ".repeat 172, i\n.if i = 100\n.byte 1\n.else\n.byte 0\n.endif\n.endrepeat"
        ));
        assert!(!hit(".repeat 16\n.byte $00\n.endrepeat"));
        assert!(!hit(".repeat 4097, i\n.byte $00\n.endrepeat"));
        assert!(!hit(".repeat n, i\nlda base+i\n.endrepeat"));
        assert!(hit(
            "base = $2fff\n.macro hide n\n.repeat n, i\nlda base+i\n.endrepeat\n.endmacro\nhide 2"
        ));
        assert!(hit(
            "base = $2fff\n.macro plus n\nlda base+n\n.endmacro\nplus 1"
        ));
        assert!(hit(
            "base = $2fff\n.macro inner n\n.repeat n, i\nlda base+i\n.endrepeat\n.endmacro\n.macro outer n\ninner n\n.endmacro\nouter 2"
        ));
        assert!(hit(
            "base = $2fff\n.macro twice n\n.repeat n+0, i\nlda base+i\n.endrepeat\n.endmacro\ntwice 2"
        ));
        assert!(hit(".macro expr n\nlda n+1\n.endmacro\nexpr $2fff"));
        assert!(hit(
            ".macro hide n\nlda n+1\n.endmacro\nhide {$2ffe+1}"
        ));
        assert!(hit(
            "base = $2fff\n.macro hide n\n.repeat n, i\nlda base+i\n.endrepeat\n.endmacro\nhide 1+1"
        ));
        assert!(hit(
            ".macro hide n\nlda addr\naddr = $2fff+n\n.endmacro\nhide 1"
        ));
        assert!(hit("base = $2fff\n.define plus(n) lda base+n\nplus 1"));
        assert!(hit("base = $2fff\n.define plus (n) lda base+n\nplus 1"));
        assert!(hit(
            "base = $2fff\n.macro one n\nlda base+n\n.endmacro\n.repeat 2, i\none i\n.endrepeat"
        ));
        assert!(hit(
            ".charmap 'A', $30\n.macro hide n\nlda n<<8\n.endmacro\nhide 'A'"
        ));
        assert!(hit(
            "base = $2fff\n.mac plus n\nlda base+n\n.endmac\nplus 1"
        ));
        assert!(hit(
            "base = $2fff\n.macro hide n\n.repeat n, i\nlda base+i\n.endrepeat\n.endmacro\nhide 4097"
        ));
        assert!(!hit(
            "base = $2fff\n.macro hide n\n.repeat n, i\nlda base+i\n.endrepeat\n.endmacro\nhide 0"
        ));
        assert!(!hit(
            ".macro run_latch wlab, xlab, n, ybase\n.repeat n, i\nmac_b zpad + i, xlab + i\n.endrepeat\nldy #ybase\n.endmacro\n.macro mac_b waddr, xaddr\nldx waddr\nstx z:$1b\n.endmacro\nrun_latch w64f, x64f, 64, 0"
        ));
        assert!(!hit(
            ".macro lfsr_run seed, steps\nlda #seed\ncpx #steps\n.endmacro\nlfsr_run $0000, 1\nlfsr_run $0001, 8"
        ));
        assert!(hit("base = $2fff\nlda .ident(\"base\")+1"));
        assert!(hit("lda .ident(\"base\")+1\nbase = $2fff"));
        assert!(hit("base = $2fff\nlda .ident ( \"base\" ) + 1"));
        assert!(hit("Base = $2fff\nlda .ident(\"Base\")+1"));
        assert!(hit(
            "base = $2fff\nlda .ident(.concat(\"b\",\"a\",\"se\"))+1"
        ));
        assert!(hit("base = $3000\nlda .ident(.concat(\"base\"))"));
        assert!(hit(
            "lab1 = $2fff\nlda .ident(.sprintf(\"lab%d\",1))+1"
        ));
        assert!(hit(
            "lab16 = $2fff\nlda .ident(.sprintf(\"lab%d\",$0f+1))+1"
        ));
        assert!(hit(
            "lab10 = $2fff\nlda .ident(.sprintf(\"lab%x\",16))+1"
        ));
        assert!(hit(
            "lab01 = $2fff\nlda .ident(.sprintf(\"lab%02x\",1))+1"
        ));
        assert!(hit(
            "labff = $2fff\nlda .ident(.sprintf(\"lab%X\",255))+1"
        ));
        assert!(hit(
            "lab0010 = $2fff\nlda .ident(.sprintf(\"lab%.4x\",16))+1"
        ));
        assert!(hit(
            "base = $2fff\nlda .ident(.sprintf(\"ba%s\",\"se\"))+1"
        ));
        assert!(hit(
            "a = $2fff\nlda .ident(.sprintf(\"%c\",97))+1"
        ));
        assert!(hit(
            "base = $2fff\n.macro hide n\nlda .ident(\"base\")+n\n.endmacro\nhide 1"
        ));
        assert!(!hit("vmadd = $2116\nstz .ident(\"vmadd\")+1"));
        assert!(!hit("base = $10\nlda .ident(\"base\")+1"));
        assert!(!hit("lda .ident(\"zpad\")+1"));
        assert!(!hit("lda .ident(.sprintf(\"%32d\",7))"));
        assert!(hit("lda .ident(.sprintf(\"%99d\",1))"));
        assert!(hit("lda .ident(.sprintf(\"%.99d\",1))"));
        assert!(!hit("vmadd = $2116\nstz vmadd+1"));
        assert!(hit("foo = $10\nlda $2fff+.defined(foo)"));
        assert!(hit("lab: .byte 0\nlda $2fff+.defined(lab)"));
        assert!(hit("lab: lda $2fff+.defined(lab)"));
        assert!(hit("bar .set $10\nlda $2fff+.def(bar)"));
        assert!(hit("base = $1800\nb: .res base\nlda .sizeof(b)*2"));
        assert!(hit("b: .byte 1,2,3\nlda .sizeof(b)*$1000"));
        assert!(hit("b: .byte \"ab\", 1\nlda .sizeof(b)*$1000"));
        assert!(hit("b: .byt 1,2\nlda .sizeof(b)*$1800"));
        assert!(hit("d: .dbyt 1\nlda .sizeof(d)*$1800"));
        assert!(hit("w: .word 1,2\nlda .sizeof(w)*$c00"));
        assert!(hit("b: .res $1800\nn = .sizeof(b)\nlda n+n"));
        assert!(hit(
            ".struct point\nxx .byte\n.endstruct\nlda $2fff+.sizeof(point)"
        ));
        assert!(!hit(
            ".struct point\nxx .byte\n.endstruct\nlda $2ffe+.sizeof(point)"
        ));
        assert!(!hit(
            ".struct s\naa .byte\n.org 8\nbb .byte\n.endstruct\nlda $2ffd+.sizeof(s)"
        ));
        assert!(hit(
            ".struct s\naa .byte\n.org 8\nbb .byte\n.endstruct\nlda $2ff8+s::bb"
        ));
        assert!(!hit(
            ".struct s\naa .byte\n.org 8\nbb .byte\n.endstruct\nlda $2fff+s::aa"
        ));
        assert!(hit(
            ".union u\naa .byte\nbb .word\n.endunion\nlda $2ffe+.sizeof(u)"
        ));
        assert!(!hit(
            ".union u\naa .byte\nbb .word\n.endunion\nlda $2ffd+.sizeof(u)"
        ));
        assert!(hit(
            ".struct point\nxx .byte\n.endstruct\npp: .tag point\nlda $2fff+.sizeof(pp)"
        ));
        assert!(hit(
            ".struct circle\n.struct point\nxx .word 2\n.endstruct\nradius .byte\n.endstruct\nlda $2ffb+.sizeof(circle)"
        ));
        assert!(hit(
            ".struct circle\n.struct point\nxx .word 2\n.endstruct\nradius .byte\n.endstruct\nlda $2ffc+.sizeof(circle::point)"
        ));
        assert!(!hit(
            ".struct s\naa .dword\nbb .faraddr\ncc .addr\ndd .dbyt\n.endstruct\nlda $2ff4+.sizeof(s)"
        ));
        assert!(hit(
            ".struct s\naa .dword\nbb .faraddr\ncc .addr\ndd .dbyt\n.endstruct\nlda $2ff5+.sizeof(s)"
        ));
        assert!(hit(
            ".struct s\n.word\n.byte\n.endstruct\nlda $2ffd+.sizeof(s)"
        ));
        assert!(hit(
            ".struct point\nxx .word\n.endstruct\n.struct s\npp .tag point 2\n.endstruct\nlda $2ffc+.sizeof(s::pp)"
        ));
        assert!(!hit(
            ".struct point\nxx .word\n.endstruct\n.struct s\npp .tag point 2\n.endstruct\nlda $2ffb+.sizeof(s)"
        ));
        assert!(hit(
            ".macro m\n.struct s\naa .byte\n.endstruct\n.endmacro\nm\nlda $2fff+.sizeof(s)"
        ));
        assert!(!hit(
            ".macro m\n.struct s\naa .byte\n.endstruct\n.endmacro\nlda $2fff+.sizeof(s)\nm"
        ));
        assert!(hit(
            ".macro m\naa .res $1800\nbb .res $1800\n.endmacro\n.struct s\nm\n.endstruct\nlda .sizeof(s)"
        ));
        assert!(!hit(
            ".if 0\n.struct s\naa .byte\n.endstruct\n.endif\nlda $2fff+.sizeof(s)"
        ));
        assert!(hit(
            ".if 1\n.struct s\naa .byte\n.endstruct\n.endif\nlda $2fff+.sizeof(s)"
        ));
        assert!(hit(
            ".proc p\n.struct s\naa .byte\n.endstruct\n.endproc\nlda $2fff+.sizeof(p::s)"
        ));
        assert!(!hit(
            ".proc p\n.struct s\naa .byte\n.endstruct\n.endproc\nlda $2fff+.sizeof(s)"
        ));
        assert!(hit(
            ".struct\nprice .res $1800\n.endstruct\nlda $1800+.sizeof(price)"
        ));
        assert!(hit(".struct\nprice .word\n.endstruct\nlda $3000+price"));
        assert!(!hit(".struct\nprice .word\n.endstruct\nlda $2fff+price"));
        assert!(!hit(
            ".struct s\naa .byte\n.endstruct\nlda $2ffd+.sizeof(s::aa)"
        ));
        assert!(!hit(
            ".struct s\naa .byte\nlda $2fff+.sizeof(s)\n.endstruct"
        ));
        assert!(hit(
            ".struct s\naa .byte\n.endunion\n.endstruct\nlda .sizeof(s)"
        ));
        assert!(hit("foo = $10\nbase = $2ffe+.defined(foo)\nlda base+1"));
        assert!(hit("foo = 1\n.repeat .defined(foo)+1, i\nlda $2fff+i\n.endrepeat"));
        assert!(hit(
            ".macro hide\n.endmacro\nlda $2fff+.definedmacro(hide)"
        ));
        assert!(hit(
            ".mac also\n.endmac\nlda $2fff+.definedmacro(also)"
        ));
        assert!(hit(
            ".macro hide\n.endmacro\nn = $2fff+.definedmacro(hide)\nlda n+0"
        ));
        assert!(!hit(
            "lda $2fff+.definedmacro(hide)\n.macro hide\n.endmacro"
        ));
        assert!(!hit("lda $2fff+.definedmacro(missing)"));
        assert!(!hit(
            ".macro hide\n.endmacro\n.delmacro hide\nlda $2fff+.definedmacro(hide)"
        ));
        assert!(hit(
            ".charmap $31, $61\nlda $2f9f+.strat(.string(1), 0)"
        ));
        assert!(!hit(
            ".charmap $31, $01\nlda $2ffe+.strat(.string(1), 0)"
        ));
        assert!(hit("base = $2fff\nlda .ident(.string(base))+1"));
        assert!(!hit("vmadd = $2116\nlda .ident(.string(vmadd))"));
        assert!(!hit("foo = 10000\nlda $2ffb+.strlen(.string(foo))"));
        assert!(hit("foo = 10000\nlda $2ffb+.strlen(.string((foo)))"));
        assert!(hit(
            "foo = 10000\nlda $2ffb+.strlen(.string(.max(foo, 1)))"
        ));
        assert!(hit("lda $2fff+.xmatch(.string(Foo), \"Foo\")"));
        assert!(hit("lda $2fff+.xmatch(.string(Foo), \"foo\")"));
        assert!(hit("lda $34b0+.strat(.string(Ab), 0)"));
        assert!(hit("lda $10+.strat(.string(Ab), 0)"));
        assert!(hit(
            "lda $2ffd+.strlen(.sprintf(\"%s\", .string(foo)))"
        ));
        assert!(!hit("lda $10+.strlen(.sprintf(\"%s\", .string(foo)))"));
        assert!(hit("lda $2ffe+.strlen(.left(1,{.string(16)}))"));
        assert!(hit(
            ".charmap $41, $61\nlda $2f9f+.strat(\"A\", 0)"
        ));
        assert!(!hit(
            ".charmap $41, $01\nlda $2ffe+.strat(\"A\", 0)"
        ));
        assert!(hit(
            ".charmap $42, $01\nlda $2fff+.strat(\"AB\", 1)"
        ));
        assert!(!hit(
            ".charmap $42, $01\nlda $2ffe+.strat(\"AB\", 1)"
        ));
        assert!(hit(
            ".charmap $41, $61\nlda $2f9f+.strat(.concat(\"A\",\"B\"), 0)"
        ));
        assert!(hit(
            ".charmap $41, $62\nlda $2f9e+.strat(.sprintf(\"%c\", 65), 0)"
        ));
        assert!(!hit(
            ".charmap $41, $61\nlda $10+.strat(.concat(\"A\",\"B\"), 1)"
        ));
        assert!(hit(".charmap later, $30\nlda $10+.strat(\"A\", 0)"));
        assert!(hit(
            ".macro outer\n.macro inner\nlda #1\n.endmacro\nlda $2fff+.definedmacro(outer)"
        ));
        assert!(!hit(
            ".macro outer\n.macro inner\nlda #1\n.endmacro\nlda $2fff+.definedmacro(inner)"
        ));
        assert!(hit(
            ".macro hide\n.endmacro\n.if 0\n.delmacro hide\n.endif\nlda $2fff+.definedmacro(hide)"
        ));
        assert!(!hit(
            ".macro hide\n.endmacro\n.if 1\n.delmacro hide\n.endif\nlda $2fff+.definedmacro(hide)"
        ));
        assert!(hit(
            ".if 0\n.else\n.macro show\n.endmacro\n.endif\nlda $2fff+.definedmacro(show)"
        ));
        assert!(!hit(
            ".if 0\n.macro hide\n.endmacro\n.else\n.macro show\n.endmacro\n.endif\nlda $2fff+.definedmacro(hide)"
        ));
        assert!(hit(
            ".if 0\n.elseif 1\n.macro hide\n.endmacro\n.endif\nlda $2fff+.definedmacro(hide)"
        ));
        assert!(hit(
            ".macro hide\n.endmacro\n.repeat 0\n.delmacro hide\n.endrepeat\nlda $2fff+.definedmacro(hide)"
        ));
        assert!(!hit(
            ".repeat 0\n.macro hide\n.endmacro\n.endrepeat\nlda $2fff+.definedmacro(hide)"
        ));
        assert!(!hit(
            ".macro hide\n.endmacro\n.repeat 1\n.delmacro hide\n.endrepeat\nlda $2fff+.definedmacro(hide)"
        ));
        assert!(!hit(
            ".ifdef missing\n.macro hide\n.endmacro\n.endif\nlda $2fff+.definedmacro(hide)"
        ));
        assert!(hit(
            ".ifndef missing\n.macro hide\n.endmacro\n.endif\nlda $2fff+.definedmacro(hide)"
        ));
        assert!(hit(
            "hide:\n.ifconst hide\n.else\n.macro show\n.endmacro\n.endif\nlda $2fff+.definedmacro(show)"
        ));
        assert!(!hit("lda $2fff+.defined(foo)\nfoo = $10"));
        assert!(!hit("lda $2fff+.defined(later)\nlater = 1"));
        assert!(!hit("foo = $2fff+.defined(foo)\nlda foo"));
        assert!(!hit("bar: .byte 1\nlda $2fff+.const(bar)"));
        assert!(!hit("b: .byte 1,2,3\nlda .sizeof(b)"));
        assert!(!hit("alone:\nlda .sizeof(alone)"));
        assert!(!hit("lda .sizeof(w)\nw: .byte 1,2,3"));
        assert!(!hit("exp_off = 2048\nlda luts + exp_off, y"));
        assert!(!hit("len = m_zero - m_empty\nlda len"));
        assert!(!hit(".res 21 - (* - title), $20"));
        assert!(hit(".p816\nlda $2fff+.ismnemonic(stz)"));
        assert!(hit(".p816\nlda $2fff+.ismnem(stz)"));
        assert!(hit(".p816\nlda $2fff+.ISMNEMONIC(stz)"));
        assert!(!hit(".p816\nlda $2fff+.ismnemonic(adc)"));
        assert!(!hit(".p816\n.p02\nlda $2fff+.ismnemonic(stz)"));
        assert!(hit(".p816\n.p02\nlda $2fff+.ismnemonic(lda)"));
        assert!(hit(".setcpu \"65816\"\nlda $2fff+.ismnemonic(bra)"));
        assert!(!hit(".p816\n.setcpu \"6502\"\nlda $2fff+.ismnemonic(stz)"));
        assert!(hit(".p816\nlda $2fff+.ismnemonic(tas)"));
        assert!(hit(".setcpu \"hu6280\"\nlda $10+.ismnemonic(lda)"));
        assert!(hit(".pushcpu\nlda $10+.ismnemonic(lda)"));
        assert!(hit(
            ".macro on\n.p816\n.endmacro\non\nlda $2fff+.ismnemonic(stz)"
        ));
        assert!(!hit(
            ".macro on\n.p816\n.endmacro\nlda $2fff+.ismnemonic(stz)\non"
        ));
        assert!(hit(
            ".macro on\n.p816\nlda $2fff+.ismnemonic(stz)\n.endmacro\non"
        ));
        assert!(hit(".p816\nn = .ismnemonic(stz)\nlda $2fff+n"));
        assert!(!hit("n = .ismnemonic(stz)\nlda $2fff+n"));
        assert!(hit(
            ".macro on\n.p816\n.endmacro\non\nn = .ismnemonic(stz)\nlda $2fff+n"
        ));
        assert!(hit(
            ".macro on\n.p816\nn = .ismnemonic(stz)\n.endmacro\non\nlda $2fff+n"
        ));
        assert!(hit(
            ".p816\n.macro on\n.p02\n.endmacro\nlda $2fff+.ismnemonic(stz)"
        ));
        assert!(!hit(
            ".p816\n.macro on\n.p02\n.endmacro\non\nlda $2fff+.ismnemonic(stz)"
        ));
        assert!(!hit(".if 0\n.p816\n.endif\nlda $2fff+.ismnemonic(stz)"));
        assert!(hit(".if 1\n.p816\n.endif\nlda $2fff+.ismnemonic(stz)"));
        assert!(!hit(
            ".repeat 0\n.p816\n.endrepeat\nlda $2fff+.ismnemonic(stz)"
        ));
        assert!(hit(
            ".repeat 1\n.p816\n.endrepeat\nlda $2fff+.ismnemonic(stz)"
        ));
        assert!(!hit(
            ".if 0\n.macro on\n.p816\n.endmacro\non\n.endif\nlda $2fff+.ismnemonic(stz)"
        ));
        assert!(hit(
            ".if later\n.p816\n.endif\nlda $10+.ismnemonic(nope)"
        ));
        assert!(hit("mode: .p816\nlda $2fff+.ismnemonic(stz)"));
        assert!(hit(
            ".if .ismnemonic(lda)\n.p816\n.endif\nlda $2fff+.ismnemonic(stz)"
        ));
        assert!(!hit(
            ".if .ismnemonic(stz)\n.p816\n.endif\nlda $2fff+.ismnemonic(stz)"
        ));
        assert!(hit("lda ($2fff+.ismnemonic(lda))"));
        assert!(!hit("foo = 1\nlda $2fff+.referenced(foo)"));
        assert!(!hit("foo = 1\nlda $2fff+.ref(foo)"));
        assert!(hit("foo = 1\nlda #foo\nlda $2fff+.referenced(foo)"));
        assert!(hit("foo = 1\nlda #foo\nlda $2fff+.ref(foo)"));
        assert!(!hit("foo:\nlda $2fff+.referenced(foo)"));
        assert!(!hit("foo = 1\n.byte .defined(foo)\nlda $2fff+.referenced(foo)"));
        assert!(!hit("w: .word 1\n.byte .sizeof(w)\nlda $2fff+.referenced(w)"));
        assert!(hit("foo:\n.ifconst foo\n.endif\nlda $2fff+.referenced(foo)"));
        assert!(!hit("foo:\n.ifdef foo\n.endif\nlda $2fff+.referenced(foo)"));
        assert!(hit("foo = 1\n.ifnconst foo\n.endif\nlda $2fff+.referenced(foo)"));
        assert!(!hit("foo = 1\n.if 0\nlda #foo\n.endif\nlda $2fff+.referenced(foo)"));
        assert!(hit("foo = 1\n.if 1\nlda #foo\n.endif\nlda $2fff+.referenced(foo)"));
        assert!(hit(
            "foo = 1\n.if later\nlda #foo\n.endif\nlda $10+.referenced(foo)"
        ));
        assert!(!hit(
            ".macro m\nlda #foo\n.endmacro\nlda $2fff+.referenced(foo)"
        ));
        assert!(hit(
            ".macro m\nlda #foo\n.endmacro\nm\nn = .referenced(foo)\nlda $2fff+n"
        ));
        assert!(!hit(
            ".macro m\nlda #foo\n.endmacro\nn = .referenced(foo)\nm\nlda $2fff+n"
        ));
        assert!(hit(
            ".macro m\nlda #foo\nn = .referenced(foo)\nlda $2fff+n\n.endmacro\nm"
        ));
        assert!(hit("foo = 1\nlda $2ffe+foo+.referenced(foo)"));
        assert!(hit("foo = 1\nlda $2fff+.referenced(foo)+foo"));
        assert!(!hit("foo = 1\nlda $2ffe+.referenced(foo)+foo"));
        assert!(!hit(
            "foo = 1\nlda $2fff+.referenced(foo)\nlda $2ffe+.referenced(foo)"
        ));
        assert!(!hit("lda #1\nlda $2fff+.referenced(lda)"));
        assert!(!hit(".byte \"lda #foo\"\nlda $2fff+.referenced(foo)"));
        assert!(hit(".export foo\nlda $2fff+.referenced(foo)"));
        assert!(!hit(".global foo\nlda $2fff+.referenced(foo)"));
        assert!(hit("foo = 1\nbar = foo\nlda $2fff+.referenced(foo)"));
        assert!(!hit(
            ".ifref foo\n.p816\n.endif\nlda $2fff+.ismnemonic(stz)"
        ));
        assert!(hit(
            "lda #foo\n.ifref foo\n.p816\n.endif\nlda $2fff+.ismnemonic(stz)"
        ));
        assert!(hit(
            ".ifnref foo\n.p816\n.endif\nlda $2fff+.ismnemonic(stz)"
        ));
        assert!(hit(
            "lda #foo\n.if .referenced(foo)\n.p816\n.endif\nlda $2fff+.ismnemonic(stz)"
        ));
        assert!(!hit(
            ".if .referenced(foo)\n.p816\n.endif\nlda $2fff+.ismnemonic(stz)"
        ));
        assert!(hit("lda $10+.referenced(1)"));
        assert!(hit("lda #foo\nlda ($2fff+.referenced(foo))"));
        assert!(hit("lda later\nlater:\nlda $2fff+.referenced(later)"));
        assert!(!hit(
            ".macro m arg\n.byte 1\n.endmacro\nm foo\nlda $2fff+.referenced(foo)"
        ));
        assert!(hit(
            "foo = 1\nlda .ident(\"foo\")\nlda $2fff+.referenced(foo)"
        ));
        assert!(!hit("foo = 1\nn = $2fff+foo-.referenced(foo)\nlda n"));
        assert!(!hit(
            "foo = 1\n.define n $2fff+foo-.referenced(foo)\nlda n"
        ));
        assert!(hit("foo:\n.word foo\nlda $2fff+.referenced(foo)"));
        assert!(!hit(
            "foo = 1\n.repeat 0\nlda #foo\n.endrepeat\nlda $2fff+.referenced(foo)"
        ));
        assert!(hit(
            "foo = 1\n.repeat 1\nlda #foo\n.endrepeat\nlda $2fff+.referenced(foo)"
        ));
        assert!(hit(".constructor foo\nlda $2fff+.referenced(foo)"));
        // A .proc scope is not separated, so a use inside it still counts.
        assert!(hit(
            ".proc bar\nlda #foo\n.endproc\nlda $2fff+.referenced(foo)"
        ));
        // `.asize` and `.isize` are 8 until a 65816 directive or a tracked
        // status bit changes them. `$2FF8+8` and `$2FF0+16` are the window.
        assert!(hit("lda $2ff8+.asize"));
        assert!(hit("lda $2ff8+.isize"));
        assert!(!hit("lda $2ff7+.asize"));
        assert!(hit("lda $2ff0+.asize+.isize"));
        assert!(!hit("lda $2fef+.asize+.isize"));
        assert!(hit("lda $10+.asize()"));
        assert!(hit(".p816\n.a16\nlda $2ff0+.asize"));
        assert!(!hit(".p816\n.a16\nlda $2fef+.asize"));
        assert!(hit(".p816\n.A16\nlda $2ff0+.ASIZE"));
        assert!(hit(".p816\nwide: .a16\nlda $2ff0+.asize"));
        assert!(hit(".p816\n.a16\n.a8\nlda $2ff8+.asize"));
        assert!(!hit(".p816\n.a16\n.a8\nlda $2ff7+.asize"));
        assert!(hit(".p816\n.i16\nlda $2ff0+.isize"));
        assert!(!hit(".p816\n.i16\nlda $2ff0+.asize"));
        assert!(hit(".p816\n.a16\nn = .asize\nlda $2ff0+n"));
        assert!(!hit("n = .asize\nlda $2ff0+n"));
        assert!(hit(".p816\n.a16\n.p02\nlda $2ff8+.asize"));
        assert!(!hit(".p816\n.a16\n.p02\nlda $2ff7+.asize"));
        assert!(hit(".p816\n.a16\n.p02\n.p816\nlda $2ff0+.asize"));
        assert!(hit(
            ".setcpu \"65816\"\n.a16\n.setcpu \"6502\"\n.setcpu \"65816\"\nlda $2ff0+.asize"
        ));
        assert!(!hit(".if 0\n.p816\n.a16\n.endif\nlda $2ff0+.asize"));
        assert!(hit(".if 1\n.p816\n.a16\n.endif\nlda $2ff0+.asize"));
        assert!(!hit(".repeat 0\n.p816\n.a16\n.endrepeat\nlda $2ff0+.asize"));
        assert!(hit(".repeat 1\n.p816\n.a16\n.endrepeat\nlda $2ff0+.asize"));
        assert!(hit(".if later\n.p816\n.a16\n.endif\nlda $10+.asize"));
        assert!(!hit(".if later\n.a16\n.endif\nlda $10+.asize"));
        assert!(hit(".p816\n.a16\n.if later\n.a8\n.endif\nlda $10+.asize"));
        assert!(!hit(
            ".p816\n.macro wide\n.a16\n.endmacro\nlda $2ff0+.asize\nwide"
        ));
        assert!(hit(
            ".p816\n.macro wide\n.a16\n.endmacro\nwide\nlda $2ff0+.asize"
        ));
        assert!(hit(
            ".p816\n.macro wide\n.a16\nlda $2ff0+.asize\n.endmacro\nwide"
        ));
        assert!(hit(
            ".p816\n.macro wide\n.a16\nn = .asize\n.endmacro\nwide\nlda $2ff0+n"
        ));
        assert!(hit(".p816\n.smart\nrep #$20\nlda $2ff0+.asize"));
        assert!(!hit(".p816\nrep #$20\nlda $2ff0+.asize"));
        assert!(hit(".p816\n.smart on\nrep #32\nlda $2ff0+.asize"));
        assert!(hit(".p816\n.smart\nrep #$20+1\nlda $2ff0+.asize"));
        assert!(!hit(".p816\n.smart\nrep #$20+1\nlda $2ff0+.isize"));
        assert!(hit(".p816\n.smart\nrep #$10\nlda $2ff0+.isize"));
        assert!(!hit(".p816\n.smart\nrep #$10\nlda $2ff0+.asize"));
        assert!(hit(".p816\n.smart\nrep #$01\n.a16\nlda $2ff0+.asize"));
        assert!(!hit(".p816\n.smart\nrep #$30\nsep #$20\nlda $2ff0+.asize"));
        assert!(hit(".p816\n.smart\nrep #$30\nsep #$20\nlda $2ff0+.isize"));
        assert!(hit(".p816\n.smart +\nrep #$20\n.smart -\nlda $2ff0+.asize"));
        assert!(!hit(".p816\n.smart off\nrep #$20\nlda $2ff0+.asize"));
        assert!(hit(".smart\n.p816\nrep #$20\nlda $2ff0+.asize"));
        assert_eq!(OP_SHAPE.iter().filter(|shape| shape.1 == 1).count(), 57);
        assert_eq!(OP_SHAPE.iter().filter(|shape| shape.1 == 2).count(), 18);
        assert_eq!(OP_SHAPE[0xAD], (3, 1));
        assert_eq!(OP_SHAPE[0xAF], (4, 2));
        assert_eq!(OP_SHAPE[0xF4], (3, 1));
        assert_eq!(OP_SHAPE[0x64], (2, 0));
        assert_eq!(OP_SHAPE[0x9C], (3, 1));
        assert!(hit(".byte $ad,$00,$30"));
        assert!(hit(".byt $ad,$00,$30"));
        assert!(hit(".BYTE $AD, $00, $30"));
        assert!(hit(".word $00ad,$0030"));
        assert!(hit(".addr $00ad,$0030"));
        assert!(hit(".dword $003000ad"));
        assert!(!hit(".dbyt $ad00,$0030"));
        assert!(hit(".byte $af,$00,$30,$00"));
        assert!(!hit(".byte $af,$00,$30,$01"));
        assert!(!hit(".byte $af,$00,$30,$7e"));
        assert!(!hit(".byte $af,$00,$30"));
        assert!(!hit(".byte $a9,$00,$30"));
        assert!(hit(".byte $f4,$00,$30"));
        assert!(hit(".byte $6c,$00,$30"));
        assert!(hit(".byte $5c,$00,$30,$00"));
        assert!(!hit(".byte $5c,$00,$30,$7e"));
        assert!(!hit(".byte $a5,$00"));
        assert!(!hit(".word 100, $ff9c, 50, 0"));
        assert!(!hit(".word 100, $ff9c, 50, 0\n.word 100, $ff9c, 50, 0"));
        assert!(hit(".byte $ea,$ad,$00,$30"));
        assert!(hit(".byte $ea,$ea,$ad,$00,$30"));
        assert!(hit(".byte $ac+1,$00,$30"));
        assert!(hit(".byte $ad,$00,$2f+1"));
        assert!(!hit(".byte 256"));
        assert!(!hit(".faraddr $013000"));
        assert!(!hit(".byte $20,$00,$05,$00,$01,$00,$00"));
        assert!(!hit(".dword $3f000000"));
        assert!(!hit(".byte $54,$00,$30"));
        assert!(!hit(".byte $82,$00,$30"));
        assert!(!hit(".byte $c2,$30"));
        assert!(!hit(".byte \"<unk>\""));
        assert!(!hit(".byte \"</s>\""));
        assert!(!hit(".byte \"AD\",$00"));
        assert!(hit("op = $ad\n.byte op,$00,$30"));
        assert!(hit(".byte $ad,$00,$30, name\nname = 0"));
        assert!(hit(".byte name,$00,$30\nname = $ad"));
        assert!(hit(".byte $ad,$00,$30, <name\nname:"));
        assert!(hit(".byte $ad,$00,name"));
        assert!(hit(".byte $af,$00,$30,name\nname:"));
        assert!(!hit(".byte $a9,name\nname:"));
        assert!(!hit(".word label\nlabel:"));
        assert!(hit(".charmap 'A', $ad\n.byte \"A\",$00,$30"));
        assert!(!hit(".charmap later, $ad\n.byte \"A\",$00,$30"));
        assert!(hit(".if 0\n.byte $ad,$00,$30\n.endif"));
        assert!(hit("row: .byte $ad,$00,$30"));
        assert!(!hit(".a16\n.byte $a9,$00,$80,$ad,$00,$30"));
        assert!(!hit(".byte $a9,$00\n.byte $80,$ad,$00,$30"));
        assert!(hit(".byte $ad,$00\n.byte $30"));
        assert!(hit(".byte $ad,$00\n\n.byte $30"));
        assert!(hit(".byte $ad,$00\n; tail\n.byte $30"));
        assert!(hit(".byte $ad,$00\n.a16\n.byte $30"));
        assert!(hit(".byte $ad,$00\n.res 1,$30"));
        assert!(hit(".byte $ad,$00\n.res 1, $2f+1"));
        assert!(!hit(".byte $ad,$00\n.res 1,$00"));
        assert!(!hit(".byte $ad,$00\n.res 1"));
        assert!(!hit(".byte $ad,$00\n.res 1,$ea"));
        assert!(!hit(".byte $ad,$00\nnop\n.byte $30"));
        assert!(!hit(".byte $ad,$00\n.if 0\n.byte $30\n.endif"));
        assert!(!hit(".byte $ad,$00\n.segment \"CODE\"\n.byte $30"));
        assert!(hit(".repeat 2\n.byte $ad,$00\n.byte $30\n.endrepeat"));
        assert!(!hit(".byte $ad,$00\n.repeat 1\n.byte $30\n.endrepeat"));
        assert!(hit(".repeat 2, i\n.byte $ad,$00,$2f+i\n.endrepeat"));
        assert!(!hit(".repeat 1, i\n.byte $ad,$00,$2f+i\n.endrepeat"));
        assert!(!hit(".byte $5c\n.word fast_body\n.byte $80\nfast_body:"));
        assert!(hit(".byte $5c\n.word hidden\n.byte $00\nhidden:"));
        assert!(hit(".byte $5c\n.word hidden\nnop\nhidden:"));
        assert!(hit(".macro row\n.byte $ad,$00\n.byte $30\n.endmacro"));
        assert!(hit(
            ".macro row\n.byte $30\n.endmacro\n.byte $ad,$00\nrow"
        ));
        assert!(!hit(
            ".macro row\n.byte $ad,$00\n.endmacro\n.byte $30"
        ));
        assert!(hit(".macro row\n.byte $ad,$00,$30\n.endmacro"));

        let scratch_dir = crate::scratch::Scratch::new("const").unwrap();
        let dir = scratch_dir.path().to_path_buf();
        let inc = dir.join("hw.inc");
        let src = dir.join("use.s");
        std::fs::write(&inc, "base = $2fff\nvmadd = $2116\n").unwrap();
        std::fs::write(&src, ".p816\n.include \"hw.inc\"\nlda base+1\nstz vmadd+1\n").unwrap();
        let mut violations = Vec::new();
        scan_file(&src, &mut violations).unwrap();
        assert!(
            violations.iter().any(|v| v.rule == "R4" && v.line == 3),
            "{violations:?}"
        );
        assert!(
            !violations.iter().any(|v| v.line == 4),
            "{violations:?}"
        );
        std::fs::write(dir.join("map.inc"), ".charmap 'A', $30\n").unwrap();
        let order = dir.join("order.s");
        std::fs::write(
            &order,
            ".p816\nlda 'A'<<8\n.include \"map.inc\"\nlda 'A'<<8\n",
        )
        .unwrap();
        violations.clear();
        scan_file(&order, &mut violations).unwrap();
        assert!(
            !violations.iter().any(|v| v.line == 2),
            "{violations:?}"
        );
        assert!(
            violations.iter().any(|v| v.rule == "R4" && v.line == 4),
            "{violations:?}"
        );
        let outside = dir.join("outside-target.inc");
        std::fs::write(&outside, "hidden = $2fff\n").unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("hid.inc")).unwrap();
        let via = dir.join("via.s");
        std::fs::write(&via, ".p816\n.include \"hid.inc\"\nlda hidden+1\n").unwrap();
        violations.clear();
        scan_file(&via, &mut violations).unwrap();
        assert!(
            !violations.iter().any(|v| v.rule == "R4"),
            "{violations:?}"
        );
    }

    #[test]
    fn planted_rules_fire() {
        let msg = planted_self_test().unwrap();
        assert!(msg.contains("planted"));
    }

    #[test]
    #[cfg(unix)] // symlinks, FIFOs or raw OsStr bytes
    fn audio_directory_accepts_only_native_source() {
        let tmp = crate::scratch::Scratch::new("audio-audit").unwrap();
        let src = tmp.path().join("src");
        let audio = src.join("audio");
        fs::create_dir_all(&audio).unwrap();
        fs::write(audio.join("cue.spcasm"), "clrp").unwrap();
        fs::write(audio.join("import.spcasm"), ".incbin driver.bin").unwrap();
        fs::write(audio.join("sample.bin"), [0xff]).unwrap();
        fs::write(src.join("escaped.spcasm"), "clrp").unwrap();
        std::os::unix::fs::symlink(audio.join("cue.spcasm"), audio.join("link.spcasm")).unwrap();
        let mut violations = Vec::new();
        audit_tree(&src, &mut violations).unwrap();
        assert_eq!(violations.len(), 4);
        assert_eq!(violations.iter().filter(|v| v.rule == "R6").count(), 3);
        assert!(violations.iter().any(|v| v.rule == "R1" && v.path.ends_with("escaped.spcasm")));
    }

    #[test]
    fn an_oversize_source_file_is_rejected() {
        let scratch_dir = crate::scratch::Scratch::new("audit-cap").unwrap();
        let dir = scratch_dir.path().to_path_buf();
        let big = dir.join("big.s");
        {
            let mut file = std::fs::File::create(&big).unwrap();
            use std::io::Write;
            file.write_all(b".p816\n").unwrap();
            file.set_len((SOURCE_READ_CAP as u64) + 1).unwrap();
        }
        let err = audit_tree(&dir, &mut Vec::new()).unwrap_err();
        assert!(err.contains("byte cap"), "{err}");
        std::fs::write(&big, ".p816\nlda $10\n").unwrap();
        let mut violations = Vec::new();
        audit_tree(&dir, &mut violations).unwrap();
        assert!(violations.is_empty(), "{violations:?}");
    }

    #[test]
    #[cfg(unix)] // symlinks, FIFOs or raw OsStr bytes
    fn a_symlink_is_rejected_and_not_followed() {
        let scratch_dir = crate::scratch::Scratch::new("audit-link").unwrap();
        let dir = scratch_dir.path().to_path_buf();
        let link = dir.join("gone.s");
        std::os::unix::fs::symlink("/no/such/tokens4snes-audit-target", &link).unwrap();
        let mut violations = Vec::new();
        audit_tree(&dir, &mut violations).unwrap();
        assert!(
            violations
                .iter()
                .any(|v| v.rule == "R1" && v.detail.contains("symlink")),
            "{violations:?}"
        );
    }

    #[test]
    #[cfg(unix)] // mkfifo
    fn a_fifo_is_rejected_and_not_opened() {
        let scratch_dir = crate::scratch::Scratch::new("audit-fifo").unwrap();
        let dir = scratch_dir.path().to_path_buf();
        let fifo = dir.join("pipe.s");
        let made = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(made.success());
        let mut violations = Vec::new();
        audit_tree(&dir, &mut violations).unwrap();
        assert!(
            violations
                .iter()
                .any(|v| { v.rule == "R1" && v.detail.contains("not a regular file") }),
            "{violations:?}"
        );
    }

    #[test]
    fn cpu_selection_requires_a_directive_and_table_inputs_are_relative() {
        assert!(selects_65816("boot: .SETCPU  \"65816\" ; native"));
        assert!(selects_65816(".p816"));
        for text in ["; .p816", ".asciiz \".p816\"", ".p816suffix"] {
            assert!(!selects_65816(text));
        }
        let root = crate::scratch::Scratch::new("audit-table-path").unwrap();
        let source = root.path().join("table.s");
        fs::write(&source, ".p816\n.incbin \"/outside/tables/x.bin\"\n").unwrap();
        let mut issues = Vec::new();
        scan_file(&source, &mut issues).unwrap();
        assert!(issues.iter().any(|issue| issue.rule == "R3"));
    }

    #[test]
    fn an_include_that_leaves_the_tree_is_rejected() {
        let scratch_dir = crate::scratch::Scratch::new("audit-inc").unwrap();
        let dir = scratch_dir.path().to_path_buf();
        std::fs::write(dir.join("stay.s"), ".p816\n.include \"hw.inc\"\n").unwrap();
        std::fs::write(dir.join("leave.s"), ".p816\n.include \"../outside.s\"\n").unwrap();
        std::fs::write(dir.join("root.s"), ".p816\n.include \"/tmp/outside.s\"\n").unwrap();
        let mut violations = Vec::new();
        audit_tree(&dir, &mut violations).unwrap();
        assert!(
            violations
                .iter()
                .any(|v| v.rule == "R3" && v.detail.contains("../outside.s")),
            "{violations:?}"
        );
        assert!(
            violations
                .iter()
                .any(|v| v.rule == "R3" && v.detail.contains("/tmp/outside.s")),
            "{violations:?}"
        );
        assert!(
            !violations
                .iter()
                .any(|v| v.path.ends_with("stay.s") && v.rule == "R3"),
            "{violations:?}"
        );
    }

    #[test]
    fn an_escaped_or_defined_path_is_rejected() {
        let scratch_dir = crate::scratch::Scratch::new("audit-esc").unwrap();
        let dir = scratch_dir.path().to_path_buf();
        std::fs::write(
            dir.join("esc.s"),
            ".p816\n.feature string_escapes\n.include \"\\x2e\\x2e/outside.s\"\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("def.s"),
            ".p816\n.define P \"../outside.s\"\n.include P\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("bin.s"),
            ".p816\n.feature string_escapes\n.incbin \"\\x2e\\x2e/secret.bin\"\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("defbin.s"),
            ".p816\n.define F \"../secret.bin\"\n.incbin F\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("stay.s"),
            ".p816\n.include \"hw.inc\"\n.incbin \"tables/w.bin\"\n",
        )
        .unwrap();
        let mut violations = Vec::new();
        audit_tree(&dir, &mut violations).unwrap();
        for name in ["esc.s", "def.s", "bin.s", "defbin.s"] {
            assert!(
                violations
                    .iter()
                    .any(|v| v.rule == "R3" && v.path.ends_with(name)),
                "{name} {violations:?}"
            );
        }
        assert!(
            !violations.iter().any(|v| v.path.ends_with("stay.s")),
            "{violations:?}"
        );
    }

    #[test]
    fn autoimport_forceimport_and_macpack_are_rejected() {
        let scratch_dir = crate::scratch::Scratch::new("audit-rt").unwrap();
        let dir = scratch_dir.path().to_path_buf();
        std::fs::write(dir.join("auto.s"), ".p816\n.autoimport on\n").unwrap();
        std::fs::write(dir.join("force.s"), ".p816\n.forceimport _printf\n").unwrap();
        std::fs::write(dir.join("pack.s"), ".p816\n.macpack longbranch\n").unwrap();
        std::fs::write(dir.join("zp.s"), ".p816\n.importzp sp\n").unwrap();
        std::fs::write(dir.join("note.s"), ".p816\nlda $10 ; .macpack longbranch\n").unwrap();
        let mut violations = Vec::new();
        audit_tree(&dir, &mut violations).unwrap();
        for (name, detail) in [
            ("auto.s", ".autoimport"),
            ("force.s", ".forceimport"),
            ("pack.s", ".macpack"),
            ("zp.s", "runtime import"),
        ] {
            assert!(
                violations
                    .iter()
                    .any(|v| v.rule == "R2" && v.path.ends_with(name) && v.detail.contains(detail)),
                "{name} {violations:?}"
            );
        }
        assert!(
            !violations.iter().any(|v| v.path.ends_with("note.s")),
            "{violations:?}"
        );
    }

    #[test]
    fn a_trailing_space_or_dot_does_not_hide_the_suffix() {
        assert_eq!(extension_key("weights.bin "), "bin");
        assert_eq!(extension_key("weights.bin."), "bin");
        assert_eq!(extension_key("weights.bin.\n"), "bin");
        assert_eq!(extension_key("script.py "), "py");
        assert_eq!(extension_key("note.md "), "md");
        assert_eq!(extension_key("weights.bin\n"), "bin");
        assert_eq!(extension_key("part\nnote.md"), "md");
        assert!(forbidden_tracked("weights.bin "));
        assert!(forbidden_tracked("weights.bin."));
    }

    #[test]
    fn a_define_alias_of_a_directive_is_rejected() {
        let scratch_dir = crate::scratch::Scratch::new("audit-alias").unwrap();
        let dir = scratch_dir.path().to_path_buf();
        std::fs::write(
            dir.join("bin.s"),
            ".p816\n.define bin .incbin\nbin \"../outside/secret.bin\"\n",
        )
        .unwrap();
        std::fs::write(dir.join("imp.s"), ".p816\n.define imp .import\nimp _printf\n").unwrap();
        let mut violations = Vec::new();
        audit_tree(&dir, &mut violations).unwrap();
        assert!(
            violations
                .iter()
                .any(|v| v.rule == "R3" && v.path.ends_with("bin.s")),
            "{violations:?}"
        );
        assert!(
            violations
                .iter()
                .any(|v| v.rule == "R2" && v.path.ends_with("imp.s")),
            "{violations:?}"
        );
    }

    #[test]
    fn a_parent_path_is_outside_the_repo() {
        assert!(stays_in_repo("src/rom_blank.s"));
        assert!(stays_in_repo("./src/rom_blank.s"));
        assert!(!stays_in_repo("../outside.md"));
        assert!(!stays_in_repo("/etc/passwd"));
        assert!(!stays_in_repo(""));
    }
}
