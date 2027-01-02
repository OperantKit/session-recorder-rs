# Sources of the files in this directory

Written by `scripts/gen_medpc_logs.py` with the Python session-recorder (commit
`92ad885`). The MED-PC files are made up: their layout is that of MED-PC and of
the programs the protocols are for, the times are drawn with fixed seeds, and
subjects and dates are invented. No recorded data is used.

`input/NAME.txt` is a data file, `NAME.dump` what `read_medpc` returns for it
(or its error), and `NAME.txt` the log that `medpc_to_okl` writes.

| Name | Data file | Protocol |
|---|---|---|
| `training` | FORMAT 1, one column, mixed line ends | `bernardy-training`, from the MSN name |
| `vdrl` | The same, with a code that has no meaning | `bernardy-vdrl`, from the MSN name |
| `R3_inhibition` | FORMAT 1, five columns, no subject in the header | `sosa-inh`, from the MSN name |
| `progressive_ratio` | FORMAT 4, with the ratios in array `Z` | `mccutcheon-prpr` |
| `no_events` | FORMAT 4, no responses and no reinforcers | `mccutcheon-prpr` |
| `magazine` | FORMAT 4, counts without time stamps | `mccutcheon-prpr` |
| `two_sessions` | FORMAT 1, two sessions and a comment | only read |
| `format_2` | Stripped without variable identification | refused |
| `condensed` | The CONDENSED header | refused |
| `row_gap` | FORMAT 1, a row of an array is missing | refused |
