# Sources of the logs in this directory

Written by the Python `operantkit-py` command (operantkit-cli, virtual subject),
for `phases.txt` by a script that puts the public Python packages together, and
for the last six by `scripts/gen_extension_logs.py` with the `OklSink` of the
Python session-recorder (commit `92ad885`). The subjects are simulated with fixed
seeds, and the values of the last six are made up; no recorded data is used.

| File | Command or script |
|---|---|
| `fr3.txt` | `operantkit-py run --schedule "FR3" --exit-reinforcers 5 --virtual-rate-hz 5.0 --seed 1` |
| `conc.txt` | `operantkit-py run --schedule 'Conc(VI 30-s, VI 60-s, COD=2-s) @algorithm("fleshler-hoffman", seed=3)' --exit-time 600 --virtual-rate-hz 0.5 --seed 4` |
| `phases.txt` | Three phases with one virtual subject (1.0 response/s, seed 2) and one clock: VI 10-s (seed 7) for 5 reinforcers in context A with a houselight, EXT for 60 s in context B, EXT for 30 s in context A with a houselight |
| `no_extension.txt` | `scripts/gen_extension_logs.py`: no codebook given |
| `apparatus.txt` | The same: `APPARATUS_CODEBOOK`, with a port that fails while a reinforcer is sent and one that is gone when the next is due, both reconnections, the first lines after them, and the reinforcers not delivered |
| `sync_pulse.txt` | The same: `SYNC_PULSE_CODEBOOK`, with pulses that have a device time and pulses that have none |
| `apparatus_sync_pulse.txt` | The same: both codebooks merged, with the lines of both |
| `trials.txt` | The same: `trial_start` and `trial_end` as operantkit-cli declares them, with a matching trial, a no-go trial and one where nothing depends on a response |
| `custom_values.txt` | The same: a type for each type of column and one without columns, with unusual values for each |
