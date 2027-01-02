# session-recorder-rs

:gb: [English README](README.md)

**セッション記録の Rust 実装。**

セッションの出来事を [OperantKitLog](https://github.com/OperantKit/OperantKitLog) (OKL) のテキストへ写し、テキストを型のある出来事へ戻す。Python 実装の [session-recorder](https://github.com/OperantKit/session-recorder) と同じ形式を読み書きし、互いの記録を読む。

## 保証

- **バイト単位の一致。** Python 実装が書いた試験用の記録は、読んで書き直すと、バイト単位で一致する。小数の表記も Python の `repr` に従う。
- **逐次性。** `OklSink` は緩衝しない。書き込みの呼び出しが返った行は、プログラムが止まっても残る。
- **非上書き。** sink は、中身のあるファイルにはヘッダを書かず、エラーとする。
- **不完全な行の除去。** 書き込みの途中で切れた最後の行を捨て、それ以前を読む。
- **仕様への適合。** OperantKitLog の[適合テスト](https://github.com/OperantKit/OperantKitLog/tree/main/spec/conformance)を、受理と拒否の両方について検査する。
- **安全性。** `unsafe` を含まない (`#![forbid(unsafe_code)]`)。

## インタフェース

```rust,no_run
use session_recorder::{
    read_log, EventSink, OklError, OklSink, OnUnknown, ResponseEvent, SessionMeta,
};

fn main() -> Result<(), OklError> {
    let mut sink = OklSink::new("demo.txt")?;
    sink.write_header(&SessionMeta::new("demo", "ManualClock", 0.0))?;
    sink.emit(
        &ResponseEvent {
            id: 1,
            timestamp: 0.5,
            operandum: None,
            device_time: None,
        }
        .into(),
    )?;
    sink.write_stimulus_on(1.0, "tone")?;
    sink.write_stimulus_off(2.0, "tone")?;

    let log = read_log("demo.txt", OnUnknown::Error)?;
    assert_eq!(log.events.len(), 1); // 反応
    assert_eq!(log.raw_records.len(), 3); // 刺激を含むすべての行
    Ok(())
}
```

`demo.txt` の本体は次のとおりである。左から、時刻 (秒)、出来事の種類、その列を示す。

```text
0.5	response	1	-	-
1.0	stimulus_on	tone
2.0	stimulus_off	tone
```

| 書き込みの対象 | 型 |
|---|---|
| ファイル | `OklSink` |
| ファイル (ディスクを待たない) | `BackgroundOklSink` |
| メモリ | `MemorySink` |
| `std::io::Write` を実装する任意の型 | `OklWriter` |

いずれも `EventSink` を実装する。

`BackgroundOklSink` は、専用のスレッドから書く。書き込みに失敗した行は手元に残し、後で順番どおりに書く。失敗の始まりと回復は、`on_failure` と `on_recovery` で知らせる。終わりに `close` を呼ぶ。`close` は最後の行まで待ってから、ファイルをディスクに書き切るよう OS に求め、どちらかに失敗すればエラーを返す。`close` を呼ばずに破棄すると、自分で閉じ、そのエラーを標準エラー出力に書く。強制終了 (Ctrl-C を含む) や `std::process::exit` で終わったときと、破棄されることのない `static` に sink を入れたときは、まだ書いていない行を失う。

装置とのポートが切れていた時間、送れなかった強化子、同期パルスを送った時刻も記録できる。`write_header_with_codebook` に `format::apparatus_codebook()` か `format::sync_pulse_codebook()` を渡す。[列の意味と読み方](https://github.com/OperantKit/session-recorder/blob/main/docs/ja/format.md#拡張-機器とのポート)

試行の始まりなど、ほかの種類の出来事も足せる。`write_header_with_codebook` に渡す codebook で種類とその列を宣言し、`write_custom` に列の名前と値を渡して 1 行ずつ書く。宣言に合わない行はエラーとし、何も書かない。

| 読み取り | 関数 |
|---|---|
| 記録の全体 | `read_log` (ファイル)、`read_str` (文字列) |
| 大きな記録の逐次読み取り | `iter_records` (ファイル)、`Records::new` (`std::io::BufRead` を実装する任意の型) |
| セッションと馴化の分離 | `schedule_sections`、`phase_sections` |

## MED-PC の変換

MED-PC IV・V のデータファイルを OKL に変換する。変換元の出来事は、行として書かれるか、対応のないコードとして数えられる。黙って失われるものはない。

`medpc::read_medpc` がファイルを読み、`medpc::medpc_to_okl` がその中のセッションを 1 つずつ記録のファイルに書く。書き出し先にファイルがあれば、置き換える。MED-PC のファイルには、コードの意味が書かれていない。変換には、そのファイルを書いたプログラムに対応する記述を要する。組み込みの記述のほか、利用者も定義できる。[変換の手順](docs/ja/medpc.md)

## Python からの利用

[python](python) ディレクトリは、この crate から Python のパッケージ `session_recorder` を作る。名前と引数は Python 実装と同じで、読み取り、書き込み、区間の切り分けはこの crate が行う。

```python
from session_recorder import OklSink, ResponseEvent, read_log

sink = OklSink("fr2.txt")
sink.write_header(session_name="demo", clock_type="ManualClock", session_start=0.0)
for i, t in enumerate([1.0, 2.0], start=1):
    sink.emit(ResponseEvent(id=i, timestamp=t))

print([e.timestamp for e in read_log("fr2.txt").events])  # [1.0, 2.0]
```

```sh
pip install "operantkit-session-recorder>=0.3"
```

`operantkit-session-recorder` の 0.3 より前の版は、[Python 実装](https://github.com/OperantKit/session-recorder)である。wheel は、Python 3.11 以上の、Linux x86_64・aarch64 (glibc)、macOS、Windows x86_64 の物がある。ほかの環境では pip がその場で組み立てるので、Rust 1.85 以上を要する。

docstring に、Rust のソースの該当行へのリンクがある。Python 実装と扱いの異なる場面がある。[違う点](docs/ja/python-parity.md#このリポジトリの-python-のパッケージ)

## 導入

Rust 1.84 以上を要する。ほかの crate には依存しない。

```toml
[dependencies]
session-recorder = { git = "https://github.com/OperantKit/session-recorder-rs" }
```

## 境界

- MED-PC の保存形式のうち、FORMAT 1 (Annotated) と FORMAT 4 (変数の識別つきの Stripped) を読む。FORMAT 2 と 3 には変数の名前が無く、エラーとする。
- 整数は 64 ビットに限る。未知の種類の報告など、Python 実装と扱いの異なる場面がある。[違う点](docs/ja/python-parity.md#違う点)

## 位置

| 層 | パッケージ |
|---|---|
| 記録の仕様 | [OperantKitLog](https://github.com/OperantKit/OperantKitLog) |
| セッションの進行 | [experiment-core-rs](https://github.com/OperantKit/experiment-core-rs) |
| **記録の読み書き** | **session-recorder-rs**、[session-recorder](https://github.com/OperantKit/session-recorder) |
| 図と分析 | [session-analyzer](https://github.com/OperantKit/session-analyzer) |

## 検証

適合テストは OperantKitLog が持つ。隣に clone して実行する。無ければ、その検査を飛ばす。

```sh
git clone https://github.com/OperantKit/OperantKitLog
git clone https://github.com/OperantKit/session-recorder-rs
cd session-recorder-rs
cargo test
```

[Python との比較](docs/ja/python-parity.md)

MIT ライセンス。[LICENSE](LICENSE)
