//! Converting a session into a log.

use super::parse::{bad, count, is_space, number, split_code, strip, MedPcSession};
use crate::error::OklError;
use crate::events::{SessionMeta, Value};
use crate::format::{
    canonical_codebook, encode_record, fmt_float, set_key, write_header, Codebook, Field,
    FieldType, COMPONENT_CHANGE, PHASE_ENTER, PHASE_EXIT, REINFORCER_END, REINFORCER_START,
    RESPONSE, STATE_CHANGE,
};
use std::collections::BTreeMap;
use std::path::Path;

/// Extension type: the head enters the food cup.
pub const HEAD_ENTRY: &str = "head_entry";
/// Extension type: the head leaves the food cup.
pub const HEAD_EXIT: &str = "head_exit";

/// The codebook of a converted log: the canonical types, [`HEAD_ENTRY`] and
/// [`HEAD_EXIT`].
pub fn medpc_codebook() -> Codebook {
    let mut codebook = canonical_codebook();
    for name in [HEAD_ENTRY, HEAD_EXIT] {
        let id = Field {
            name: "id".to_string(),
            ty: FieldType::Int,
            optional: false,
        };
        codebook.set(name, vec![id]);
    }
    codebook
}

/// One body line of the log to be written.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Session time.
    pub timestamp: f64,
    /// Event type, one of [`medpc_codebook`].
    pub type_name: String,
    /// Columns by their name; one that is not named is written as missing.
    pub args: Vec<(String, Option<Value>)>,
    /// Whether the line stands for no event of the file: a session start that
    /// the file does not record, or the boundary of a phase or a component.
    pub synthesised: bool,
}

/// What a protocol makes of one session.
///
/// Every event of the file is one row that is not synthesised, or is counted in
/// `unmapped`.
#[derive(Clone, Debug, PartialEq)]
pub struct Converted {
    /// The lines of the log, in order.
    pub rows: Vec<Row>,
    /// How many events the file has.
    pub source_events: usize,
    /// How often each code without a meaning occurs.
    pub unmapped: BTreeMap<String, usize>,
    /// Entries for the header of the log. An entry takes the place of an
    /// earlier one with the same key.
    pub metadata: Vec<(String, Value)>,
}

impl Converted {
    /// The number of rows that stand for an event of the file.
    pub fn primary(&self) -> usize {
        self.rows.len() - self.synthesised()
    }

    /// The number of rows that were added.
    pub fn synthesised(&self) -> usize {
        self.rows.iter().filter(|row| row.synthesised).count()
    }
}

/// How to read what one MSN program writes.
///
/// For another program than those of [`PROTOCOLS`], make one with a function or a
/// closure of your own; `docs/en/medpc.md` has an example.
#[derive(Clone, Copy)]
pub struct Protocol<'a> {
    /// The name written to the header of the log.
    pub name: &'a str,
    /// Turns a session into rows.
    pub convert: &'a dyn Fn(&MedPcSession) -> Result<Converted, OklError>,
}

impl Protocol<'static> {
    /// The protocol of [`PROTOCOLS`] with this name.
    pub fn named(name: &str) -> Result<Self, OklError> {
        PROTOCOLS
            .into_iter()
            .find(|protocol| protocol.name == name)
            .ok_or_else(|| {
                let known = known_protocols();
                OklError::MedPc(format!("unknown protocol {name:?}; known: {known:?}"))
            })
    }
}

/// The built-in protocols, for the published programs of three public data sets.
///
/// - `bernardy-vdrl` and `bernardy-training`: Bernardy (2025), nose-poke VDRL
///   and VI training (array `D` / `C`, ticks of 10 ms).
/// - `sosa-inh`: Sosa et al. (2026), Pavlovian conditioned inhibition and then
///   DRL 10 s (array `J`, ticks of 10 ms).
/// - `mccutcheon-prpr`: McCutcheon (2022), FR and PR lever pressing (FORMAT 4,
///   time stamps in seconds in `B` and `D`).
pub const PROTOCOLS: [Protocol<'static>; 4] = [
    Protocol {
        name: "bernardy-vdrl",
        convert: &bernardy_vdrl,
    },
    Protocol {
        name: "bernardy-training",
        convert: &bernardy_training,
    },
    Protocol {
        name: "sosa-inh",
        convert: &sosa_inh,
    },
    Protocol {
        name: "mccutcheon-prpr",
        convert: &mccutcheon_prpr,
    },
];

fn known_protocols() -> Vec<&'static str> {
    let mut names = PROTOCOLS.map(|protocol| protocol.name).to_vec();
    names.sort_unstable();
    names
}

/// The built-in protocol for the MSN name of an annotated file. Files of FORMAT
/// 4 have no such name and always need a protocol from the caller.
pub fn guess_protocol(session: &MedPcSession) -> Option<Protocol<'static>> {
    let name = match session.header.msn.as_deref()? {
        "VDRL" => "bernardy-vdrl",
        "Training" => "bernardy-training",
        // The second has the same codes and arrays; one box used it.
        "A inhibicion" | "A inhibicion c7" => "sosa-inh",
        _ => return None,
    };
    Protocol::named(name).ok()
}

// ---------------------------------------------------------------------------
// The rows of a session
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Rows {
    rows: Vec<Row>,
    unmapped: BTreeMap<String, usize>,
    // The last id of each type.
    responses: i64,
    reinforcers: i64,
    entries: i64,
    exits: i64,
    component: &'static str,
}

fn text(value: impl Into<String>) -> Value {
    Value::Str(value.into())
}

fn next(id: &mut i64) -> Value {
    *id += 1;
    Value::Int(*id)
}

impl Rows {
    fn add<const N: usize>(
        &mut self,
        timestamp: f64,
        type_name: &str,
        args: [(&str, Option<Value>); N],
        synthesised: bool,
    ) {
        self.rows.push(Row {
            timestamp,
            type_name: type_name.to_string(),
            args: args.map(|(name, value)| (name.to_string(), value)).to_vec(),
            synthesised,
        });
    }

    /// A change of the session's state or of its component.
    fn change(&mut self, t: f64, type_name: &str, from: &str, to: &str, synthesised: bool) {
        let args = [("from", Some(text(from))), ("to", Some(text(to)))];
        self.add(t, type_name, args, synthesised);
    }

    /// A change to another component than the present one.
    fn enter(&mut self, t: f64, to: &'static str, synthesised: bool) {
        self.change(t, COMPONENT_CHANGE, self.component, to, synthesised);
        self.component = to;
    }

    fn response(&mut self, t: f64) {
        let id = next(&mut self.responses);
        let args = [("id", Some(id)), ("operandum", Some(Value::Int(0)))];
        self.add(t, RESPONSE, args, false);
    }

    fn reinforcer_start(&mut self, t: f64, operandum: Option<i64>) {
        let args = [
            ("id", Some(next(&mut self.reinforcers))),
            ("potency", Some(Value::Float(1.0))),
            ("operandum", operandum.map(Value::Int)),
        ];
        self.add(t, REINFORCER_START, args, false);
    }

    fn unmapped(&mut self, code: &str) {
        *self.unmapped.entry(code.to_string()).or_default() += 1;
    }

    fn converted(self, source_events: usize, metadata: Vec<(&str, Value)>) -> Converted {
        let metadata = metadata.into_iter().map(|(k, v)| (k.to_string(), v));
        Converted {
            rows: self.rows,
            source_events,
            unmapped: self.unmapped,
            metadata: metadata.collect(),
        }
    }
}

fn event_array(session: &MedPcSession, letter: char) -> Result<&[String], OklError> {
    let array = session.arrays.get(&letter).map(Vec::as_slice);
    array
        .or_else(|| session.scalars.get(&letter).map(std::slice::from_ref))
        .ok_or_else(|| bad(&session.source, format!(": event array {letter} not found")))
}

/// The time in seconds and the code of each event, from ticks of 10 ms.
fn events(session: &MedPcSession, letter: char) -> Result<Vec<(f64, &str)>, OklError> {
    let tokens = event_array(session, letter)?.iter();
    let events =
        tokens.map(|token| split_code(token).map(|(tick, code)| (tick as f64 / 100.0, code)));
    events.collect()
}

/// The values of an array, for the header.
fn array_text(session: &MedPcSession, letter: char) -> Option<Value> {
    session.arrays.get(&letter).map(|v| text(v.join(" ")))
}

// ---------------------------------------------------------------------------
// Bernardy (2025): VDRL and VI training
// ---------------------------------------------------------------------------

fn bernardy_vdrl(session: &MedPcSession) -> Result<Converted, OklError> {
    let mut rows = Rows::default();
    let events = events(session, 'D')?;
    for &(t, code) in &events {
        match code {
            "123" => rows.change(t, STATE_CHANGE, "IDLE", "RUNNING", false),
            "200" | "210" => rows.response(t),
            "300" => rows.reinforcer_start(t, Some(0)),
            "310" => {
                let id = Value::Int(rows.reinforcers);
                let args = [("id", Some(id)), ("operandum", Some(Value::Int(0)))];
                rows.add(t, REINFORCER_END, args, false);
            }
            "789" => rows.change(t, STATE_CHANGE, "RUNNING", "FINISHED", false),
            _ => rows.unmapped(code),
        }
    }
    let mut metadata = vec![
        ("medpc.tick_s", Value::Float(0.01)),
        ("medpc.reinforcement_period_s", Value::Float(3.0)),
        ("operandum_labels.0", text("nose poke")),
    ];
    metadata.extend(array_text(session, 'A').map(|v| ("medpc.array.A", v)));
    metadata.extend(array_text(session, 'L').map(|v| ("medpc.array.L", v)));
    if let Some(scale) = session.arrays.get(&'A').and_then(|a| a.get(2)) {
        let schedule = text(format!("VDRL (scale A(2) = {scale} s)"));
        metadata.push(("medpc.schedule", schedule));
    }
    Ok(rows.converted(events.len(), metadata))
}

fn bernardy_training(session: &MedPcSession) -> Result<Converted, OklError> {
    let mut rows = Rows::default();
    let events = events(session, 'C')?;
    for &(t, code) in &events {
        match code {
            "111" => rows.change(t, STATE_CHANGE, "IDLE", "RUNNING", false),
            "200" => rows.response(t),
            "400" => rows.reinforcer_start(t, Some(0)),
            "999" => rows.change(t, STATE_CHANGE, "RUNNING", "FINISHED", false),
            _ => rows.unmapped(code),
        }
    }
    let mut metadata = vec![
        ("medpc.tick_s", Value::Float(0.01)),
        ("operandum_labels.0", text("nose poke")),
    ];
    metadata.extend(array_text(session, 'A').map(|v| ("medpc.array.A", v)));
    metadata.extend(array_text(session, 'I').map(|v| ("medpc.array.I", v)));
    // I is a fixed list of intervals with the mean 100; the value of the VI is
    // A(4).
    if let Some(interval) = session.arrays.get(&'A').and_then(|a| a.get(4)) {
        let interval = number(&session.source, interval)?;
        if interval > 0.0 {
            let schedule = text(format!("VI {}s", fmt_general(interval)));
            metadata.push(("schedule.spec_dsl", schedule));
        }
    }
    Ok(rows.converted(events.len(), metadata))
}

// ---------------------------------------------------------------------------
// Sosa et al. (2026): Pavlovian conditioned inhibition, then DRL 10 s
// ---------------------------------------------------------------------------

fn sosa_inh(session: &MedPcSession) -> Result<Converted, OklError> {
    // The codes are those of the MSN program. The README of the data set has
    // the onset (.3/.4) and the offset (.23/.24) of a trial the wrong way round.
    let mut rows = Rows {
        component: "ITI",
        ..Rows::default()
    };
    let events = events(session, 'J')?;
    for &(t, code) in &events {
        let pci = [("label", Some(text("PCI")))];
        let drl = [("label", Some(text("DRL")))];
        match code {
            "999" => {
                rows.change(t, STATE_CHANGE, "IDLE", "RUNNING", false);
                rows.add(t, PHASE_ENTER, pci, true);
            }
            "987" => rows.enter(t, "preCS", false),
            "300" => rows.enter(t, "A+", false),
            "400" => rows.enter(t, "AX-", false),
            "200" => {
                rows.reinforcer_start(t, None);
                // The offset of A+ is not recorded (it shares a tick with the
                // first food delivery); that delivery closes the trial.
                if rows.component == "A+" {
                    rows.enter(t, "ITI", true);
                }
            }
            "240" => rows.enter(t, "ITI", false),
            "100" => {
                let id = next(&mut rows.entries);
                rows.add(t, HEAD_ENTRY, [("id", Some(id))], false);
            }
            "110" => {
                let id = next(&mut rows.exits);
                rows.add(t, HEAD_EXIT, [("id", Some(id))], false);
            }
            "998" => rows.add(t, PHASE_EXIT, pci, false),
            "531" => {
                rows.add(t, PHASE_ENTER, drl, false);
                rows.enter(t, "DRL", true);
            }
            "307" | "310" => rows.response(t),
            "218" => rows.reinforcer_start(t, Some(0)),
            "155" | "154" => {
                rows.add(t, PHASE_EXIT, drl, false);
                rows.change(t, STATE_CHANGE, "RUNNING", "FINISHED", true);
            }
            _ => rows.unmapped(code),
        }
    }
    let mut metadata = vec![
        ("medpc.tick_s", Value::Float(0.01)),
        ("medpc.reinforcement_period_s.PCI", Value::Float(0.02)),
        ("medpc.reinforcement_period_s.DRL", Value::Float(4.0)),
        ("schedule.spec_dsl", text("DRL 10s")),
        ("operandum_labels.0", text("left lever")),
    ];
    metadata.extend(array_text(session, 'A').map(|v| ("medpc.array.A", v)));
    Ok(rows.converted(events.len(), metadata))
}

// ---------------------------------------------------------------------------
// McCutcheon (2022): FR and PR, FORMAT 4, seconds
// ---------------------------------------------------------------------------

fn times(session: &MedPcSession, letter: char) -> Result<Vec<f64>, OklError> {
    let values = event_array(session, letter)?.iter();
    let mut times = values
        .map(|v| number(&session.source, v))
        .collect::<Result<Vec<_>, _>>()?;
    // The program writes a negative value at the start of an array.
    if times.first().is_some_and(|t| *t < 0.0) {
        times.remove(0);
    }
    Ok(times)
}

fn mccutcheon_prpr(session: &MedPcSession) -> Result<Converted, OklError> {
    let source = &session.source;
    let scalar = |letter| session.scalars.get(&letter);
    let experiment = session.header.experiment.as_deref().unwrap_or_default();
    let experiment = experiment.to_uppercase();
    let end = |rows: &mut Rows| -> Result<(), OklError> {
        if let Some(t) = scalar('T') {
            let t = number(source, t)?;
            rows.change(t, STATE_CHANGE, "RUNNING", "FINISHED", true);
        }
        Ok(())
    };
    let mut rows = Rows::default();
    rows.change(0.0, STATE_CHANGE, "IDLE", "RUNNING", true);
    let mut metadata = vec![("medpc.tick_s", Value::Float(1.0))];
    if experiment.starts_with("MAG") {
        // Magazine training has counts only, no time stamps.
        end(&mut rows)?;
        metadata.extend(scalar('A').map(|v| ("medpc.var.A", text(v))));
        metadata.extend(scalar('C').map(|v| ("medpc.var.C", text(v))));
        return Ok(rows.converted(0, metadata));
    }

    let (presses, deliveries) = (times(session, 'B')?, times(session, 'D')?);
    for (letter, times) in [('A', &presses), ('C', &deliveries)] {
        let Some(declared) = scalar(letter) else {
            continue;
        };
        if usize::try_from(count(source, declared)?) != Ok(times.len()) {
            return Err(bad(
                source,
                format!(": {letter} = {declared} but {} time stamps", times.len()),
            ));
        }
    }
    let source_events = presses.len() + deliveries.len();
    let presses = presses.into_iter().map(|t| (t, false));
    let deliveries = deliveries.into_iter().map(|t| (t, true));
    let mut merged: Vec<(f64, bool)> = presses.chain(deliveries).collect();
    // A response comes before a reinforcer at the same time. Adding 0.0 makes
    // -0.0 and 0.0 one time; `nan` comes last.
    merged.sort_by(|(t, a), (u, b)| (t + 0.0).total_cmp(&(u + 0.0)).then(a.cmp(b)));
    for (t, is_delivery) in merged {
        if is_delivery {
            rows.reinforcer_start(t, Some(0));
        } else {
            rows.response(t);
        }
    }
    end(&mut rows)?;

    metadata.push(("operandum_labels.0", text("lever")));
    metadata.extend(scalar('X').map(|v| ("medpc.var.X", text(v))));
    if let Some(rest) = experiment.strip_prefix("FR") {
        let digits: Vec<char> = rest.chars().take_while(char::is_ascii_digit).collect();
        if let [ratio] = digits.as_slice() {
            metadata.push(("schedule.spec_dsl", text(format!("FR {ratio}"))));
        }
    }
    let ratios = session.arrays.get(&'Z').map(Vec::as_slice);
    if let (true, Some([first, second, ..])) = (experiment.starts_with("PR"), ratios) {
        metadata.push(("medpc.pr.start", text(first)));
        let second = number(source, second)?;
        let step = second - number(source, first)?;
        metadata.push(("medpc.pr.step", text(fmt_general(step))));
    }
    Ok(rows.converted(source_events, metadata))
}

/// `f"{value:g}"` of Python: six significant digits without the zeros at the
/// end.
fn fmt_general(value: f64) -> String {
    if !value.is_finite() {
        return fmt_float(value);
    }
    let trim = |digits: &str| match digits.contains('.') {
        true => digits
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string(),
        false => digits.to_string(),
    };
    let text = format!("{value:.5e}");
    let (mantissa, exponent) = text.split_once('e').expect("`{:e}` writes an exponent");
    let exponent: i32 = exponent.parse().expect("the exponent is an integer");
    if (-4..6).contains(&exponent) {
        return trim(&format!("{value:.*}", (5 - exponent) as usize));
    }
    let sign = if exponent < 0 { '-' } else { '+' };
    format!("{}e{sign}{:02}", trim(mantissa), exponent.abs())
}

// ---------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------

/// A field of one or two digits in a range.
fn digits(field: &str, range: std::ops::RangeInclusive<u32>) -> Option<u32> {
    let is_field = field.len() <= 2 && field.bytes().all(|b| b.is_ascii_digit());
    let value = field.parse().ok().filter(|_| is_field)?;
    range.contains(&value).then_some(value)
}

/// The start of the session in ISO 8601; `None` if the header has no date
/// `M/D/YY` and time `H:M:S` that exist.
fn wall_clock(session: &MedPcSession) -> Option<String> {
    let date = session.header.start_date.as_deref()?;
    let time = session.header.start_time.as_deref()?;
    let date: Vec<&str> = date.trim_end_matches(is_space).split('/').collect();
    let time: Vec<&str> = strip(time).split(':').collect();
    let ([month, day, year], [hour, minute, second]) = (date.as_slice(), time.as_slice()) else {
        return None;
    };
    let month = digits(month, 1..=12)?;
    // A day of one digit may have a space before it.
    let day = match day.strip_prefix(' ') {
        Some(day) => digits(day, 1..=9).filter(|_| day.len() == 1)?,
        None => digits(day, 1..=31)?,
    };
    let year = digits(year, 0..=99).filter(|_| year.len() == 2)?;
    let year = year + if year < 69 { 2000 } else { 1900 };
    let days = match month {
        4 | 6 | 9 | 11 => 30,
        // Every fourth year from 1969 to 2068 is a leap year, 2000 too.
        2 if year % 4 == 0 => 29,
        2 => 28,
        _ => 31,
    };
    let (hour, minute, second) = (
        digits(hour, 0..=23)?,
        digits(minute, 0..=59)?,
        digits(second, 0..=59)?,
    );
    (day <= days).then(|| format!("{year}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}"))
}

/// The subject in the header, or else in the name of the file: `Subject <id>`
/// at its end, or `R<n>` between underscores.
fn subject(session: &MedPcSession) -> Option<String> {
    let subject = strip(session.header.subject.as_deref().unwrap_or_default());
    if !subject.is_empty() {
        return Some(subject.to_string());
    }
    let stem = session.source.file_stem()?.to_str()?;
    let stem = stem.strip_suffix('\n').unwrap_or(stem);
    let named = stem
        .match_indices("Subject")
        .map(|(at, label)| stem[at + label.len()..].trim_start_matches(is_space))
        .find(|id| !id.is_empty() && !id.contains(is_space));
    let numbered = || {
        stem.split('_').find(|part| {
            let digits = part.strip_prefix('R').unwrap_or_default();
            !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
        })
    };
    named.or_else(numbered).map(str::to_string)
}

/// Write a session as an OKL v1 log.
///
/// Without a `protocol`, [`guess_protocol`] chooses one from the MSN name; if
/// there is none, that is an error. The directory of `out_path` is made if it
/// is missing, and a file that is already there is replaced; on an error before
/// the writing it is left as it is. The result has the counts of the events.
///
/// ```no_run
/// use session_recorder::medpc::{medpc_to_okl, read_medpc, Protocol};
///
/// # fn main() -> Result<(), session_recorder::OklError> {
/// let protocol = Protocol::named("mccutcheon-prpr")?;
/// for (n, session) in read_medpc("data.txt")?.iter().enumerate() {
///     medpc_to_okl(session, format!("session_{n}.txt"), Some(&protocol))?;
/// }
/// # Ok(())
/// # }
/// ```
pub fn medpc_to_okl(
    session: &MedPcSession,
    out_path: impl AsRef<Path>,
    protocol: Option<&Protocol<'_>>,
) -> Result<Converted, OklError> {
    let source = &session.source;
    let protocol = match protocol {
        Some(protocol) => *protocol,
        None => guess_protocol(session).ok_or_else(|| {
            let known = known_protocols();
            bad(
                source,
                format!(": cannot infer a protocol; pass one of {known:?}"),
            )
        })?,
    };
    let converted = (protocol.convert)(session)?;
    let (primary, unmapped) = (
        converted.primary(),
        converted.unmapped.values().sum::<usize>(),
    );
    if primary + unmapped != converted.source_events {
        return Err(bad(
            source,
            format!(
                ": {primary} primary + {unmapped} unmapped != {} source",
                converted.source_events
            ),
        ));
    }

    let header = &session.header;
    let given = |field: &Option<String>| field.clone().filter(|value| !value.is_empty());
    let name = given(&header.msn)
        .or_else(|| given(&header.experiment))
        .unwrap_or_else(|| protocol.name.to_string());
    let mut meta = SessionMeta::new(name.clone(), "MED-PC", 0.0);
    meta.subject_id = subject(session);
    meta.experiment_name = given(&header.experiment);
    meta.protocol_id = Some(name);
    meta.wall_clock_start = wall_clock(session);

    let mut set = |key: &str, value: Value| set_key(&mut meta.metadata, key.to_string(), value);
    set("medpc.protocol", text(protocol.name));
    set("medpc.format", text(session.format.name()));
    set(
        "medpc.source_events",
        Value::Int(converted.source_events as i64),
    );
    set(
        "medpc.synthesised_lines",
        Value::Int(converted.synthesised() as i64),
    );
    for (key, field) in [
        ("medpc.file", &header.file),
        ("medpc.box", &header.box_id),
        ("medpc.group", &header.group),
        ("medpc.end_date", &header.end_date),
        ("medpc.end_time", &header.end_time),
    ] {
        if let Some(value) = given(field) {
            set(key, text(value));
        }
    }
    if !converted.unmapped.is_empty() {
        let codes = converted.unmapped.iter();
        let codes: Vec<String> = codes.map(|(code, n)| format!(".{code}:{n}")).collect();
        set("medpc.unmapped_codes", text(codes.join(" ")));
    }
    for (key, value) in &converted.metadata {
        set(key, value.clone());
    }

    let codebook = medpc_codebook();
    let mut out = Vec::new();
    write_header(&mut out, &meta, Some(&codebook))?;
    for row in &converted.rows {
        let line = encode_record(row.timestamp, &row.type_name, &row.args, &codebook)?;
        out.extend_from_slice(line.as_bytes());
        out.push(b'\n');
    }
    let out_path = out_path.as_ref();
    if let Some(directory) = out_path.parent() {
        std::fs::create_dir_all(directory)?;
    }
    std::fs::write(out_path, out)?;
    Ok(converted)
}
