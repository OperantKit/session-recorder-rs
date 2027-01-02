# Python のパッケージとの比較

:gb: [English](../en/python-parity.md)

## 同じ点

- ヘッダ、正式な codebook、エスケープ、出来事の種類ごとの列。
- 小数の書き方: `format::fmt_float` は Python の `repr(float)` と同じ文字列を返す。
- `iter_records` が 1 件ずつ返す記録と、誤りで止まる行。
- `schedule_sections` と `phase_sections` が返す区間。

テストで確かめていること:

- OperantKitLog の valid のファイルは全部読めて、書き戻しても値が変わらない。
  invalid のファイルは全部、ファイルに書かれた理由で拒否する。
- valid のファイルは、`03-tsv-escapes.txt` と `04-empty-body.txt` を除いて、書き戻すと
  バイト単位で一致する。この 2 つは Python の writer でも一致しない。
- Python が書いた記録 (`tests/fixtures/okl/`) は、書き直すとバイト単位で一致する。
- Python のテストが使う記録 (`tests/fixtures/python_tests/`) から、そのテストが
  期待するとおりの記録と区間が得られる。

Python のパッケージを実際に動かして確かめるスクリプトが 2 つある。
`scripts/check_python_roundtrip.py` は逆の向き (この crate が書いた物を Python が読む) を
確かめる。`scripts/check_python_reading.py` は、上の記録、OperantKitLog のファイル、
壊れた行や途中で切れた行のある記録について、両方が同じ記録と区間を返すことを確かめる。

## 違う点

| 場面 | Python | この crate |
|---|---|---|
| codebook に無い種類 | `"warn"`・`"skip"`・`"error"` | `OnUnknown::Skip` か `OnUnknown::Error`。何も表示せず、飛ばした種類は `SessionLog::unknown_types` に入る (`iter_records` は知らせない) |
| 存在しないファイル | 誤りになる | `iter_records` は誤りになる。`read_log` は空の記録として読む |
| `iter_records` で、ファイルが無い、またはヘッダが壊れている | 最初の記録を求めたときに誤りになる | 呼び出した時点で誤りになる |
| `iter_records` の読み方 | 先にファイル全体を読む。UTF-8 でないバイトがあれば、最初の記録より前に誤りになる | 1 行ずつ読む。UTF-8 でないバイトがあっても、それより前の記録は返す |
| ヘッダの未知の最上位のキー | 警告し、`metadata` に残す | `metadata` に残し、`unknown_keys` に並べる |
| `wall_clock_start` | 日時として読む | ファイルの文字列のまま持ち、検査しない |
| 行の区切り | Unicode の行の区切りを全部使う | 仕様どおり LF と CRLF だけ |
| 最後の行が文字の途中で切れている | 復号の誤りになる | 書きかけの最後の行と同じく捨てる |
| 整数 | 大きさの制限なし | 64 ビット。超える値は誤りになる |

MED-PC のファイルの読み込みは含まない。

## テスト

```bash
cargo test
```

適合テストは、親ディレクトリのどれかの隣にある OperantKitLog の checkout か、
`OKL_CONFORMANCE_ROOT` (`valid/` と `invalid/` を持つディレクトリ) からファイルを読む。
どちらも無ければ `SKIP` と表示して通る (`cargo test -- --nocapture` で見える)。
