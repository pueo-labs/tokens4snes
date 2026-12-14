# Stock tool slot development control

Compare the existing rules-only tool selector with the same selector plus explicit decimal argument binding. Use the same public, seven-column typed probe file used by `tool-rules` and `probe-int --typed-tools`.

```text
tokens4snes-cli tool-slots --probes tool-dev.tsv --show
tokens4snes-cli tool-rules --probes tool-dev.tsv --show
```

The command reports the input SHA-256, case and family counts, exact ordered arguments and effect, wrong calls, abstentions, and false calls on the no-call controls. Compare the full denominators on matching input hashes. It runs the three pure Rust tools against a private copy of each case's input state to score effects.

## Rule-gated copying

The request is printable ASCII and at most 256 bytes. The binder records up to four explicit, positive, unsigned decimal integers as original byte spans and `u16` values. An isolated dice expression such as `2d6` supplies two spans. Signed, fractional, malformed, overflowing and excess numerals fail closed. English number words and implied arguments remain available to the existing rules-only control.

A rule must identify a supported action first. The binder accepts it only when each argument matches a distinct span in source order and every extracted span is used. Equal-valued spans remain separate. The rule control can resolve `Roll a 20-sided die`; the binder withholds it because there is no explicit count. Both controls abstain on requests outside the rules grammar. Nothing writes live state. This experiment measures the value and coverage cost of restricting arguments to exact numeric copies. The restriction cannot improve exact dispatch above its rules-only control.

## Copy coverage upper bound

The command enumerates all valid tool arguments made from the spans alone. Multiplication and dice use two distinct ordered slots. Conversion uses one. The existing pure-tool bounds filter the candidates. After enumeration, the oracle checks whether the labeled tool has a legal binding, whether its exact ordered arguments are present, and whether multiple bindings are available. It counts different source slots separately even when their values match. The oracle measures which arguments are available given the labeled tool.

At four slots the enumeration is bounded by 28 candidates before range filtering, with 12 multiplication pairs, 12 dice pairs and four conversions. A cartridge representation can hold each slot in four bytes with an 8-bit start offset, an 8-bit length, and a 16-bit value. Four slots plus a count fit in 17 bytes, exclusive of the input buffer and other turn state. This is a layout bound for a potential native implementation.

The command runs on the host with the same typed labels as the current scorer. Learned routing and native parity remain later gates. Use public development families for these measurements.

## December 14 development comparison

The [replay study](assistant.md#retaining-chat-during-tool-training) inputs give the following host results. The oracle column counts cases where the correct labeled call was somewhere in the set. It cannot choose the right tool or resolve ambiguity for a user.

| Input | Rules exact | Rules with slots exact | False calls for each | Oracle coverage | Multiple bindings for the labeled tool |
| --- | ---: | ---: | ---: | ---: | ---: |
| Unfamiliar wording | 4/30 | 2/30 | 0/30 | 16/30 | 7/30 |
| Familiar wording | 60/60 | 57/60 | No controls | 57/60 | 28/60 |

Keep the rules-only route as a control. Requiring decimal spans loses calls without adding correct dispatches. Even a perfect selector over the existing slots would miss 14 of 30 unfamiliar calls. Measure explicit number words and unambiguous implied arguments separately before training a selector. Keep negative cases for wrong units, wrong operations and out-of-range values.
