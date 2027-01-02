# MED-PC のデータを変換する

:gb: [English](../en/medpc.md)

MED-PC のデータファイルには、出来事のコードが何を意味するかが書かれていません。それを決めているのは、ファイルを書いた MSN プログラムです。そのため `medpc_to_okl` は、プロトコルを受け取ります。組み込みの 4 つのプロトコル (`bernardy-vdrl`、`bernardy-training`、`sosa-inh`、`mccutcheon-prpr`。`medpc::PROTOCOLS` にあります) は、3 つの公開データセット (Bernardy, 2025; McCutcheon, 2022; Sosa et al., 2026) の公開されたプログラムに対応しています。Annotated 形式のファイルは `MSN:` の行からプロトコルを判定します。FORMAT 4 のファイルにはプログラム名が無いため、`Some(&Protocol::named("mccutcheon-prpr")?)` のように指定します。

```rust
use session_recorder::medpc::{medpc_to_okl, read_medpc};
use session_recorder::{read_log, OklError, OnUnknown, SessionEvent, Value};

fn main() -> Result<(), OklError> {
    let dir = std::env::temp_dir().join(format!("medpc-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    // MED-PC FORMAT 1 (Annotated) のファイル
    std::fs::write(
        dir.join("S1.txt"),
        "Start Date: 01/02/24\nEnd Date: 01/02/24\nSubject: S1\nExperiment: demo\n\
         Group: 1\nBox: 2\nStart Time:  9:05:07\nEnd Time: 10:00:00\nMSN: Training\n\
         A:\n     0:  0.000  60000.000  10.000  3.000  15.000\n\
         C:\n     0:  0.111  1250.200  3100.400  6000.999\n",
    )?;
    for (i, session) in read_medpc(dir.join("S1.txt"))?.iter().enumerate() {
        // プロトコルは MSN から判定する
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

元のファイルの出来事はすべて、1 行に書かれるか、対応なし (ヘッダの `medpc.unmapped_codes`) として数えられます。ファイルに記録されていないセッション開始など、変換の側で足した行は `medpc.synthesised_lines` に数えられます。書き出し先に同じ名前のファイルがあれば、置き換えます。

MED-PC の取り込みが読めるのは、プロトコルのあるプログラムだけです。それらのプログラムが記録する餌皿への頭部の進入・退出は拡張の種類 `head_entry` / `head_exit` として書かれ、`read_log` はこれらを `events` ではなく `raw_records` に入れます。

## 別の MSN プログラム

`MedPcSession` を `Converted` に変える関数かクロージャを書き、`Protocol` に入れて渡します。

```rust
use session_recorder::format::RESPONSE;
use session_recorder::medpc::{split_code, Converted, Protocol, Row};
use session_recorder::Value;

// 配列 E は、反応 1 回につき 1 つの要素を持つ (10 ms 単位)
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

行にも `unmapped` にも入っていない出来事があると、`medpc_to_okl` は誤りを返し、何も書きません。

## Python のパッケージでの名前

| Python | この crate |
|---|---|
| `EVENT_TYPE_HEAD_ENTRY`、`EVENT_TYPE_HEAD_EXIT` | `HEAD_ENTRY`、`HEAD_EXIT` |
| `MEDPC_CODEBOOK` | `medpc_codebook()` |
| `session.header["start_date"]`。無い項目はキーが無い | `session.header.start_date`。無い項目は `None` |
| `session.header["box"]` | `session.header.box_id` (`box` は予約語) |
| `session.scalars["D"]`、`session.arrays["C"]` | `session.scalars[&'D']`、`session.arrays[&'C']` |
| `session.declared["arrays"]`。Annotated のファイルでは空の `dict` | `session.declared` の `DeclaredCounts`。Annotated のファイルでは `None` |
| `session.format == "annotated"` | `MedPcFormat::Annotated`。`name()` がこの語を返す |
| `PROTOCOLS["sosa-inh"]` | `Protocol::named("sosa-inh")?` |
| `PROTOCOLS["mine"] = Protocol("mine", f)` の後に `protocol="mine"` | `Some(&Protocol { name: "mine", convert: &f })` |
| `guess_protocol(session)` は名前を返す | `Protocol` を返す。名前は `name` にある |
| `Row.type`、`Converted.primary`、`Converted.synthesised` | `Row::type_name`、`Converted::primary()`、`Converted::synthesised()` |
| `ValueError` | `OklError::MedPc` |

[Python と違う点](python-parity.md#med-pc-のファイル)

## 参考文献

- Bernardy, J. L. (2025). *Supplemental material: Feedback function and performance on variable differential reinforcement of low rates: Tempus urgit vel abundat?* [Data set]. Harvard Dataverse. https://doi.org/10.7910/DVN/BXVB2F
- McCutcheon, J. (2022). *Progressive ratio in protein-restricted vs. non-restricted rats* [Data set]. Zenodo. https://doi.org/10.5281/zenodo.5409201
- Sosa, R., Mata-Luévanos, J., Tapia-de-Jesús, A., Saavedra, P., & Buenrostro-Jáuregui, M. (2026). *Longitudinal association between different indices of behavioral inhibition* [Data set]. Zenodo. https://doi.org/10.5281/zenodo.19164959
