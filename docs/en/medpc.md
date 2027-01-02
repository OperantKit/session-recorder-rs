# Converting MED-PC data

:jp: [日本語版](../ja/medpc.md)

A MED-PC data file does not say what its event codes mean; the MSN program that wrote it does. `medpc_to_okl` therefore takes a protocol. The four built-in protocols (`bernardy-vdrl`, `bernardy-training`, `sosa-inh`, `mccutcheon-prpr`; `medpc::PROTOCOLS`) cover the published programs of three public datasets (Bernardy, 2025; McCutcheon, 2022; Sosa et al., 2026). Annotated files are matched to a protocol by their `MSN:` line; FORMAT 4 files carry no program name and need one, such as `Some(&Protocol::named("mccutcheon-prpr")?)`.

```rust
use session_recorder::medpc::{medpc_to_okl, read_medpc};
use session_recorder::{read_log, OklError, OnUnknown, SessionEvent, Value};

fn main() -> Result<(), OklError> {
    let dir = std::env::temp_dir().join(format!("medpc-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    // A MED-PC FORMAT 1 (annotated) file.
    std::fs::write(
        dir.join("S1.txt"),
        "Start Date: 01/02/24\nEnd Date: 01/02/24\nSubject: S1\nExperiment: demo\n\
         Group: 1\nBox: 2\nStart Time:  9:05:07\nEnd Time: 10:00:00\nMSN: Training\n\
         A:\n     0:  0.000  60000.000  10.000  3.000  15.000\n\
         C:\n     0:  0.111  1250.200  3100.400  6000.999\n",
    )?;
    for (i, session) in read_medpc(dir.join("S1.txt"))?.iter().enumerate() {
        // The protocol is guessed from MSN.
        let result = medpc_to_okl(session, dir.join(format!("session_{i}.txt")), None)?;
        let unmapped: usize = result.unmapped.values().sum();
        assert_eq!(result.primary() + unmapped, result.source_events);
    }

    let log = read_log(dir.join("session_0.txt"), OnUnknown::Error)?;
    let schedule = ("schedule.spec_dsl".to_string(), Value::Str("VI 15s".to_string()));
    assert!(log.meta.metadata.contains(&schedule));
    assert!(matches!(
        log.events.as_slice(),
        [
            SessionEvent::StateChange(_),
            SessionEvent::Response(_),
            SessionEvent::ReinforcerStart(_),
            SessionEvent::StateChange(_),
        ]
    ));
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}
```

Every source event becomes one line or is counted as unmapped (`medpc.unmapped_codes` in the header); lines the converter adds, such as a session start the file does not record, are counted in `medpc.synthesised_lines`. A file that is already at the destination is replaced.

The MED-PC importer reads only programs with a protocol. Food-cup entries and exits from those programs are written as the extension types `head_entry` / `head_exit`; `read_log` keeps them in `raw_records`, not in `events`.

## Another MSN program

Write a function or a closure that turns a `MedPcSession` into a `Converted`, and pass it in a `Protocol`:

```rust
use session_recorder::format::RESPONSE;
use session_recorder::medpc::{split_code, Converted, Protocol, Row};
use session_recorder::Value;

// Array E has one element per response, in ticks of 10 ms.
let protocol = Protocol {
    name: "presses",
    convert: &|session| {
        let events = session.arrays.get(&'E').cloned().unwrap_or_default();
        let mut rows = Vec::new();
        for (token, id) in events.iter().zip(1..) {
            let (tick, _code) = split_code(token)?;
            rows.push(Row {
                timestamp: tick as f64 / 100.0,
                type_name: RESPONSE.to_string(),
                args: vec![("id".to_string(), Some(Value::Int(id)))],
                synthesised: false,
            });
        }
        Ok(Converted {
            rows,
            source_events: events.len(),
            unmapped: Default::default(),
            metadata: Vec::new(),
        })
    },
};
// medpc_to_okl(&session, "log.txt", Some(&protocol))?;
```

`medpc_to_okl` returns an error, and writes nothing, if an event is neither a row nor counted in `unmapped`.

## The names of the Python package

| Python | This crate |
|---|---|
| `EVENT_TYPE_HEAD_ENTRY`, `EVENT_TYPE_HEAD_EXIT` | `HEAD_ENTRY`, `HEAD_EXIT` |
| `MEDPC_CODEBOOK` | `medpc_codebook()` |
| `session.header["start_date"]`; a missing key | `session.header.start_date`; `None` |
| `session.header["box"]` | `session.header.box_id` (`box` is a reserved word) |
| `session.scalars["D"]`, `session.arrays["C"]` | `session.scalars[&'D']`, `session.arrays[&'C']` |
| `session.declared["arrays"]`; an empty `dict` for an annotated file | `session.declared`, a `DeclaredCounts`; `None` |
| `session.format == "annotated"` | `MedPcFormat::Annotated`; `name()` gives the word |
| `PROTOCOLS["sosa-inh"]` | `Protocol::named("sosa-inh")?` |
| `PROTOCOLS["mine"] = Protocol("mine", f)`, then `protocol="mine"` | `Some(&Protocol { name: "mine", convert: &f })` |
| `guess_protocol(session)` gives the name | gives the `Protocol`; its `name` is the name |
| `Row.type`, `Converted.primary`, `Converted.synthesised` | `Row::type_name`, `Converted::primary()`, `Converted::synthesised()` |
| `ValueError` | `OklError::MedPc` |

[Where the two differ](python-parity.md#med-pc-files)

## References

- Bernardy, J. L. (2025). *Supplemental material: Feedback function and performance on variable differential reinforcement of low rates: Tempus urgit vel abundat?* [Data set]. Harvard Dataverse. https://doi.org/10.7910/DVN/BXVB2F
- McCutcheon, J. (2022). *Progressive ratio in protein-restricted vs. non-restricted rats* [Data set]. Zenodo. https://doi.org/10.5281/zenodo.5409201
- Sosa, R., Mata-Luévanos, J., Tapia-de-Jesús, A., Saavedra, P., & Buenrostro-Jáuregui, M. (2026). *Longitudinal association between different indices of behavioral inhibition* [Data set]. Zenodo. https://doi.org/10.5281/zenodo.19164959
