# Python のパッケージとの比較

:gb: [English](../en/python-parity.md)

## 同じ点

- ヘッダ、正式な codebook、エスケープ、出来事の種類ごとの列。
- 小数の書き方: `format::fmt_float` は Python の `repr(float)` と同じ文字列を返す。

テストで確かめていること:

- OperantKitLog の valid のファイルは全部読めて、書き戻しても値が変わらない。
  invalid のファイルは全部、ファイルに書かれた理由で拒否する。
- valid のファイルは、`03-tsv-escapes.txt` と `04-empty-body.txt` を除いて、書き戻すと
  バイト単位で一致する。この 2 つは Python の writer でも一致しない。
- Python が書いた記録 (`tests/fixtures/okl/`) は、書き直すとバイト単位で一致する。

逆の向き (この crate が書いた物を Python が読む) は
`scripts/check_python_roundtrip.py` で確かめる。

## 違う点

| 場面 | Python | この crate |
|---|---|---|
| codebook に無い種類 | `"warn"`・`"skip"`・`"error"` | `OnUnknown::Skip` か `OnUnknown::Error`。何も表示せず、飛ばした種類は `SessionLog::unknown_types` に入る |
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
