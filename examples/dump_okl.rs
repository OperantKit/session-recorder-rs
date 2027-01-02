//! Print what the reading functions return for an OKL v1 log: the records one
//! at a time, the schedule sections and the phases.
//!
//! ```text
//! cargo run --example dump_okl -- in.txt
//! ```
//!
//! `scripts/check_python_reading.py` compares the output with that of Python.

use session_recorder::format::{encode_str, fmt_float, ParsedRecord, PhaseContext};
use session_recorder::{
    encode_event, iter_records, phase_sections, read_log, schedule_sections, OklError, OnUnknown,
    SessionEvent, Value,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [path] = args.as_slice() else {
        eprintln!("usage: dump_okl <in.txt>");
        std::process::exit(2);
    };
    for (name, on_unknown) in [("error", OnUnknown::Error), ("skip", OnUnknown::Skip)] {
        println!("on_unknown {name}");
        for result in [records(path, on_unknown), sections(path, on_unknown)] {
            if let Err(e) = result {
                println!("{}", kind(&e));
            }
        }
    }
}

/// The distinctions that Python's exceptions make too.
fn kind(error: &OklError) -> &'static str {
    match error {
        OklError::UnknownType(_) => "error: undeclared type",
        OklError::Io(_) => "error: unreadable",
        _ => "error: invalid",
    }
}

fn records(path: &str, on_unknown: OnUnknown) -> Result<(), OklError> {
    println!("records");
    for record in iter_records(path, on_unknown)? {
        println!("  {}", record_line(&record?));
    }
    Ok(())
}

fn sections(path: &str, on_unknown: OnUnknown) -> Result<(), OklError> {
    let log = read_log(path, on_unknown)?;
    for s in schedule_sections(&log)? {
        println!("schedule {} {}", time(s.start_time), time(s.end_time));
        contents(s.events, s.raw_records);
    }
    for p in phase_sections(&log)? {
        let PhaseContext {
            name,
            time: when,
            location,
            cue,
        } = p.context;
        println!(
            "phase {} {} {} ended_by={} has_schedule={} name={} time={} location={} cue={}",
            encode_str(p.label),
            time(Some(p.start_time)),
            time(p.end_time),
            text(p.ended_by),
            p.has_schedule.map_or("-".to_string(), |b| b.to_string()),
            text(name.as_deref()),
            text(when.as_deref()),
            text(location.as_deref()),
            text(cue.as_deref()),
        );
        contents(p.events, p.raw_records);
    }
    Ok(())
}

fn contents(events: &[SessionEvent], records: &[ParsedRecord]) {
    for event in events {
        println!("  event {}", encode_event(event));
    }
    for record in records {
        println!("  record {}", record_line(record));
    }
}

fn record_line(record: &ParsedRecord) -> String {
    let mut line = format!("{} {}", fmt_float(record.timestamp), record.type_name);
    for (name, value) in &record.args {
        let value = match value {
            None => "-".to_string(),
            Some(Value::Int(i)) => format!("int:{i}"),
            Some(Value::Float(f)) => format!("float:{}", fmt_float(*f)),
            Some(Value::Str(s)) => format!("str:{}", encode_str(s)),
            Some(Value::Bool(b)) => format!("bool:{b}"),
        };
        line.push_str(&format!(" {name}={value}"));
    }
    line
}

fn time(value: Option<f64>) -> String {
    value.map_or("-".to_string(), fmt_float)
}

fn text(value: Option<&str>) -> String {
    value.map_or("-".to_string(), encode_str)
}
