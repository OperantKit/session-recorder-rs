# Python のパッケージとの比較

:gb: [English](../en/python-parity.md)

## 同じ点

- ヘッダ、正式な codebook、エスケープ、出来事の種類ごとの列。
- 装置とのポートについての行と同期パルスの行、それらを宣言する codebook。ヘッダが
  宣言していない種類の行は誤りになり、何も書かない。
- 小数の書き方: `format::fmt_float` は Python の `repr(float)` と同じ文字列を返す。
- `iter_records` が 1 件ずつ返す記録と、誤りで止まる行。
- `schedule_sections` と `phase_sections` が返す区間。

テストで確かめていること:

- OperantKitLog の valid のファイルは全部読めて、書き戻しても値が変わらない。
  invalid のファイルは全部、ファイルに書かれた理由で拒否する。
- valid のファイルは、`04-empty-body.txt` を除いて、書き戻すとバイト単位で一致する。
  このファイルは出来事の種類を 1 つも宣言しておらず、どちらの writer も、代わりに
  正式な種類を書く。
- Python が書いた記録 (`tests/fixtures/okl/`) は、書き直すとバイト単位で一致する。
  ポートについての行と同期パルスのある記録は、Python と同じ呼び出しからも、同じ
  バイトになる。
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
| U+001F だけの行 | 空白の行として飛ばす | 誤りになる |
| 行の区切り | Unicode の行の区切りを全部使う | 仕様どおり LF と CRLF だけ |
| 最後の行が文字の途中で切れている | 復号の誤りになる | 書きかけの最後の行と同じく捨てる |
| 整数 | 大きさの制限なし | 64 ビット。超える値は誤りになる |

### 書き込み

| 場面 | Python | この crate |
|---|---|---|
| 正式な codebook 以外を使う | `write_header(codebook=...)` | `write_header_with_codebook` |
| `sync_pulse` | `write_custom` で書く。ヘッダが宣言したほかの種類も書ける | `write_sync_pulse` で書く。ほかの種類を書くメソッドは無い。行は `format::encode_record` で作れる |
| ヘッダが `sync_pulse` を別の列で宣言している | ヘッダの列で書く | 誤りになる |
| それまでに書いた行 | `OklSink.lines` | メモリに残さない |

### `BackgroundOklSink`

| 場面 | Python | この crate |
|---|---|---|
| ファイルが消された、またはディスクが外れてディレクトリだけが残った | 記録の途中から新しいファイルを作る | ほかの失敗と同じ扱い。行を手元に残し、`on_failure` を呼ぶ |
| プログラムが作業ディレクトリを変えた | 相対パスが別のファイルを指す | 同じファイルに書き続ける |
| 書き込みに失敗している間の `close` | 次の試みまで待つ。その前に時間が切れると、試さずに諦める | すぐに試し、その後は間隔ごとに試し、時間が切れたときに最後の 1 回を試す |
| `close` が書けなかった行 | `lines` に、ほかの行と一緒にある | `unwritten` にある。ファイルが終わっている所の次のバイトから始まる |
| そのあとの 2 度目の `close` | 何も起きない | 同じエラーを返す |
| 閉じなかった | プログラムが終わるときに閉じる (`sys.exit` と Ctrl-C を含む) | 破棄されるときに閉じ、そのときのエラーを標準エラー出力に書く。`std::process::exit`、Ctrl-C (プログラムが自分で処理する場合を除く)、`static` に入れた sink では閉じず、待っている行を失う |
| コールバックの中での `close` | `RuntimeError` になる。閉じる動作は始まり、セッション側の `close` が結果を返す | 同じ。誤りは、種類が `Deadlock` の `OklError::Io` |
| 全部の行を書いた後、`close` の時にファイルが無い (名前を変えた場合も) | 何も知らせない | `give_up_after` の間探し、見つからなければ `OklError::Io` を返す |
| 書き込みのスレッドが、自身の誤りで止まった | 行がたまり続け、`close` は何も知らせない | 次の記録が誤りになり、`close` が書けなかった行の数を知らせる |

OS は、行のバイトを受け取った後で、保存できないと気づくことがある。Python は書くたびに
ファイルを閉じ、閉じるのに失敗すれば `on_failure` を呼ぶが、`close` は何も知らせない。
この crate は、セッションの途中では知らせない。`close` が、ファイルをディスクに書き切るよう
OS に 1 回求め (`fsync`)、失敗すれば `OklError::Io` を返す。セッションの途中で起きた誤りが、
そのときにもう一度返るかは、OS による。この処理ができないファイルシステム、機器のファイル、
パイプでは、誤りにしない。

`close` までは、書いた行は、プログラムが止まっても残るが、停電では失われることがある。
Python は、ディスクに書き切るよう求めることをしない。

MED-PC のファイルの読み込みは含まない。

## テスト

```bash
cargo test
```

適合テストは、親ディレクトリのどれかの隣にある OperantKitLog の checkout か、
`OKL_CONFORMANCE_ROOT` (`valid/` と `invalid/` を持つディレクトリ) からファイルを読む。
どちらも無ければ `SKIP` と表示して通る (`cargo test -- --nocapture` で見える)。
