# Sources of the logs in this directory

The logs that the tests of the Python `session-recorder` read, kept as its tests
write them. They are made up for the tests; no recorded data is used.

| File | Test |
|---|---|
| `habituation_training_post.txt` | `test_sections.py`: `test_schedule_section_leaves_out_habituation_and_post_session`, `test_schedule_section_includes_the_state_changes_that_bound_it`, `test_phase_sections_hold_their_own_events` |
| `same_time.txt` | `test_sections.py`: `test_lines_at_the_same_time_are_split_by_their_order` |
| `no_state_change.txt` | `test_sections.py`: `test_log_without_state_change_is_one_schedule_section` |
| `no_phase_lines.txt` | `test_sections.py`: `test_log_without_phase_lines` |
| `two_runs_finished.txt`, `two_runs_idle.txt` | `test_sections.py`: `test_each_run_of_the_schedule_is_a_section` |
| `pause.txt` | `test_sections.py`: `test_a_pause_does_not_end_the_section` |
| `unfinished.txt` | `test_sections.py`: `test_unfinished_session_and_open_phase_have_no_end` |
| `never_running.txt` | `test_sections.py`: `test_state_changes_that_never_reach_running_give_no_section` |
| `exit_pairing.txt` | `test_sections.py`: `test_exit_pairs_with_the_most_recent_enter_of_its_label` |
| `two_open_phases.txt` | `test_sections.py`: `test_exit_closes_the_later_of_two_open_phases_with_one_label` |
| `outside_event_types.txt` | `test_sections.py`: `test_records_outside_the_event_types_are_kept` |
| `empty.txt` | `test_sections.py`: `test_empty_file`; `test_reader.py`: `test_empty_file_reads_as_empty_log` |
| `whitespace.txt` | `test_reader.py`: `test_empty_file_reads_as_empty_log` |
| `round_trip.txt` | `test_reader.py`: `test_read_log_round_trip` |
| `session_start.txt` | `test_reader.py`: `test_meta_timestamp_is_session_start` |
| `blank_line.txt` | `test_reader.py`: `test_iter_records_skips_blank_body_lines` |
| `crlf.txt` | `test_reader.py`: `test_reader_accepts_crlf` |
| `unknown_type_between.txt` | `test_reader.py`: `test_reader_warns_on_unknown_type_when_asked` |
| `unknown_type_only.txt` | `test_reader.py`: `test_reader_errors_on_unknown_type_by_default` |
| `unknown_type_first.txt` | `test_reader.py`: `test_reader_silent_skip` |
| `parsed_record.txt` | `test_reader.py`: `test_iter_records_yields_parsed_records` |
| `torn_last_line.txt` | `test_reader.py`: `test_torn_write_last_line_is_discarded` |
| `extension_type.txt` | `test_reader.py`: `test_read_log_keeps_declared_extension_types_out_of_events` |
