# Execution shortcut inventory

A shortcut bypasses an existing semantic path under an additional assumption.
Required type semantics and storage invariants remain active. The inventory is
partial. The aggregate disables registered groups only.

| Engine feature | Guard or entry | Fallback |
| --- | --- | --- |
| `disable-call-shortcuts` | VM CALL in scalar calls and getters | Regular invocation and callback |
| `disable-direct-results` | Scalar call direct result | Execute scalar register body |
| `disable-nested-calls` | Bounded self calls | Normal activation after a scalar miss |
| `disable-scalar-calls` | VM scalar guest calls only, included in call shortcuts | Regular invocation with getters unchanged |
| `disable-loop-regions` | VM REGION at both back edges, including the indexed loop’s scoped dense replacement and append modes | Return to instruction dispatch |
| `disable-scalar-fusion` | VM SCALAR at adjacent operations and tests | Commit each word separately |
| `disable-field-fusion` | VM FIELD at numeric updates, borrowed records and store steps | Individual field operations |
| `disable-call-frame` | Direct guest CALL frame setup without callback state | Use the common guest activation path |
| `disable-base-forwarding` | Implicit derived constructor forwarding to a guest base | Execute the verified constructor body including rest and super instructions |
| `disable-unary-dispatch` | Direct numeric operand for unary builtins and string indexing | Dispatch through the regular native service |
| `disable-promise-arguments` | Pass up to four Promise.try arguments through the inline callback payload | Borrow the remaining arguments through the resumable service route |
| `disable-immediate-callback` | Synchronous native callback completion | Suspend the calling operation and restore its route after the callback |
| `disable-native-getter` | Direct binary getter evaluation in hinted reads and synchronous callbacks | Use the registered method on the original receiver |
| `disable-bound-borrow` | Borrow an unchanged argument range when either side of a bound call is empty | Materialize arguments through the regular bound route |
| `disable-decimal-parse` | Parse short decimals directly from UTF-16 | Validate and copy ASCII input to the supplied buffer and use the general binary64 parser |
| `disable-integer-decimal` | Render exact safe integers directly in ASCII and UTF-16 | Use the general shortest decimal formatter |
| `disable-wrapper-sharing` | Share a dynamic string handle with its wrapper | Copy through the literal backing path. An additional live allocation can exhaust small heaps earlier. |
| `disable-eval-inline` | Store direct eval keys of up to 12 UTF-16 units inline | Use the same fallible owned allocation as longer keys. Cache admission and alias relinking are unchanged. |
| `disable-root-words` | Instruction and literal operands in unit zero | Resolve the owning unit and its offsets through the common address space. |
| `disable-root-functions` | Function metadata in unit zero | Resolve the owning unit and its offsets through the common address space. |
| `disable-root-constants` | Number constants in unit zero | Resolve the owning unit and its offsets through the common address space. |
| `disable-one-shot` | Bounded pure instruction window in try_execute_scalar | Start a resumable task. The one_shot integration test exercises this API directly |
| `disable-empty-concat` | Return the nonempty string operand for empty concatenation | Perform ordinary addition with normal allocation limits |
| `disable-numeric-scratch` | Convert numeric strings of at most 128 UTF-16 units using stack storage | Use the same fallible owned buffer as longer strings after the same budget check |
| `disable-key-scratch` | Use caller scratch space for short temporary keys | Materialize owned key units after the same coercion |
| `disable-literal-key` | Borrow program literals for transient property operations or copy their spelling directly | Use ordinary key conversion and storage |
| `disable-frame-collection` | Stack-only root collection for a standalone register frame | Use the full call-context root trace, including pending handles |
| `disable-literal-dispatch` | Standalone Define with a literal string key | Use the ordinary VM property frame, including proxy handling and collection retries |
| `disable-literal-batching` | VM LITERAL at array and object initialization | Individual definitions |
| `disable-literal-storage` | Heap literal definitions using compact or inline insertion and initial capacity hints | Route through ordinary text descriptor definition with the same validation and logical charge |
| `disable-layout-identity` | Direct slot mapping for intact shared layouts | Select the nth live slot through the deletion mask even when empty |
| `disable-name-pairs` | One- and two-unit comparisons for full and indexed field names | Compare the entire optional UTF-16 slice |
| `disable-short-compare` | Fixed-width comparisons for short inline names | Ordinary UTF-16 slice equality |
| `disable-small-scan` | Linear search across up to four entries | Use the underlying layout lookup for every size |
| `disable-iterator-result` | Construct value and done together in two compact fields | Define both ordinary properties on the unpublished result in order, preserving budget and publication boundaries. |
| `disable-name-directory` | Optional hash directory for named records at 48 fields | Keep insertion-ordered fields and search names directly. The negative filter has its own switch. |
| `disable-name-filter` | Negative membership bit filter on full property tables | Skip filter construction and confirm names directly |
| `disable-index-cursor` | Dense offsets and neighbouring numeric cursor probes | Lower bound on the sorted prefix with exact key verification |
| `disable-symbol-tail` | Last field proves the absence of a symbol suffix | Locate the string boundary by partitioning the full table |
| `disable-index-spelling` | Skip spelling construction during ordered insertion into numeric storage | Construct the field name and take its numeric index before storing the same compact entry |
| `disable-index-probes` | Dense, tail and predecessor probes on the sorted numeric prefix | Binary lower bound with key verification |
| `disable-append-dispatch` | Early dynamic string plus literal dispatch | Ordinary addition including string storage and quota checks |
| `disable-proxy-skip` | Proxy absence tests in heap identity checks and VM traversal for converted names and symbols | Walk the chain up to the first descriptor or proxy |
| `disable-dense-truncate` | Count removed UTF-16 digits arithmetically for configurable dense tails | Visit occupied indices and account for each descriptor |
| `disable-resize-batch` | VM consumes multiple deletions from the remaining instruction budget | Resume each deletion separately with the saved length target |
| `disable-index-append` | Append beyond the numeric tail | Locate the sorted position, insert and update length |
| `disable-callback-body` | Inline register execution for scalar getter, native callback, search, fold and sort bodies | Ordinary guest calls and resumable callbacks |
| `disable-numeric-scan` | Batch numeric argument validation and forwarding | Check one argument per step with the same rooted input |
| `disable-math-prefix` | Consume additional numeric arguments after conversion | Convert one argument at a time |
| `disable-dense-codes` | Encode a dense argument range in one pass | Use ordinary code conversion and string construction |
| `disable-movement-prefix` | Contiguous fill, copy and reverse operations | Perform resumable property operations |
| `disable-sort-storage` | Numeric sort buffer for bounded input lengths | Ordinary tagged value buffer |
| `disable-sort-transfer` | Batch sort snapshot and writeback | Read and write individual properties |
| `disable-sort-merge` | Numeric sort runs and comparator pairs | Resume individual merge operations |
| `disable-conversion-dispatch` | Direct Number and BigInt conversion from call registers | Use the registered conversion method through Invocation |
| `disable-generator-dispatch` | Direct generator next from call registers | Resume through the generator method |
| `disable-service-reentry` | Retain the native target across paid continuation steps | Resolve each suspended instruction through ordinary dispatch |
| `disable-service-realm` | Skip native callee realm comparison when only one realm exists | Compare callee and current bindings, retaining caller realm for proxy internal methods |
| `disable-target-realm` | Resolve an alternate constructor prototype locally when no realms are suspended | Resolve the target, enter its realm and restore the previous selection |
| `disable-service-index-spelling` | Fixed-width unsigned index spelling after a native element miss | Convert the numeric property key with ordinary ToString |
| `disable-callback-argument-elision` | Omit saved callback inputs for functions that cannot observe their argument list | Retain and charge every nonempty guest callback argument list |
| `disable-forward-argument-elision` | Skip unobserved forwarded arguments | Retain and charge the input snapshot |
| `disable-tail-argument-elision` | Skip unobserved tail arguments | Retain and charge the input snapshot |
| `disable-tail-window` | Shrink a paid direct tail window without the general admission checks | Use the regular tail transfer with preflight |
| `disable-small-window-pool` | Retain a second cleared register allocation up to 32 slots | Use only the general spare register window |
| `disable-service-index-read` | Direct own index reads during native operations | Resolve the decimal property name through ordinary lookup |
| `disable-equal-length-write` | Skip an equal writable array length assignment | Execute the strict length assignment |
| `disable-array-dispatch` | VM register calls for array push, pop and iterator next | Dispatch through the native invocation protocol |
| `disable-push-prefix` | Writable array push prefix in the native library | Read length and assign each argument through the ordinary cursor |
| `disable-text-buffer-reuse` | Refill overwritten inline or exact-capacity text storage | Reclaim at the same boundary and discard the old storage before joining |
| `disable-inline-text` | Store up to ten UTF-16 units directly in the arena for names, joins and type labels | Publish a vector with the same logical charge |
| `disable-object-pool` | Cache cleared object headers when the host explicitly requests a pool | Keep the requested reservation and validation, allocate each header normally and drop swept objects |
| `disable-scope-header` | Inline the parent edge of a zero-cell lexical scope | Allocate the ordinary binding vector with the same logical charge |
| `disable-scope-reuse` | Empty closure activation shared with the active frame or a weak child of the same parent | Allocate a fresh lexical edge and decline scalar probes that require a cached edge |
| `disable-binding-read` | Direct data extraction from ordinary name tables in Heap::own_hint | Use ordinary own descriptor resolution without consulting the caller’s hint |
| `disable-slot-hints` | Reuse of property offsets on ordinary and shared tables, including writes | Resolve each key by position and refresh the output hint |
| `disable-miss-shortcuts` | VM MISS at pristine name and index misses | Ordinary property lookup |
| `disable-stringify-root` | Return primitive roots without a traversal frame | Use the normal options and conversion states |
| `disable-stringify-holder` | Omit an unobservable root holder | Always allocate and initialize the root wrapper |
| `disable-stringify-leaf` | Emit a nested primitive array or record without a child frame | Enter the regular child traversal |
| `disable-stringify-length` | Read an array length descriptor directly | Read the length property and perform ToLength |
| `disable-stringify-names` | Enumerate plain record names from storage | Use the internal Object.keys operation |
| `disable-stringify-record` | Serialize a plain record as a run | Snapshot its names before visiting each property |
| `disable-stringify-index` | Read an own array entry without converting its name | Materialize the key and perform normal property lookup |
| `disable-stringify-run` | Emit runs of dense array elements | Convert and emit individual elements |
| `disable-stringify-data` | Read ordinary data descriptors before invoking Get | Enter the property access and hook states |
| `disable-sequence-adoption` | Move an owned segment into an empty sequence with no separator or borrowed fragments | Reserve and append the same units after admission |
| `disable-json-plain-text` | Plain UTF-16 scan and block copy in both JSON quote outputs | Scalar escape sizing and emission |
| `disable-stringify-prefix` | Inline separators and short unescaped keys | Quote keys and build ordinary output segments |
| `disable-json-batching` | JSON scalar runs and sibling records | Parser steps |
| `disable-record-replacement` | Compiler private record replacement | Keep materialized objects and original register allocation |
| `disable-array-prefix` | Compiler flat array binding | Emit iterator acquisition, reads and close |
| `disable-direct-properties` | VM DIRECT for ordinary dispatch loads, indexed loads, stores and direct reads from runs | Resume normal property dispatch |
| `disable-hinted-reads` | VM HINTED for literal memory reads and native getter shortcuts | Lookup with explicit receiver |
| `disable-index-definitions` | Library result numeric index definitions | Convert the property key and define an own data property |

Build a single diagnostic with `python -B tools/rvbench.py build ruvex --disable disable-loop-regions`.
Use `--disable diagnostic-general` for the aggregate. Output lives in
`target/<feature>/release`. The older `--unfused` group covers the VM dispatch groups only. Some paths interact. For example a fused conditional branch
can enter a loop region. Disabling its producer also removes that opportunity.

Compiler switches affect newly compiled sources only. Rebuild bytecode from
the same source for each configuration. Already emitted instructions retain
their specified behavior. Different bytecode can change fuel consumption and
heap pressure. Compare results at sufficient budgets and test resource limits
separately. Do not use a shared RVBC file to assess compiler changes.

Temporary object reads, membership tests and deletes materialize the entire
coerced UTF-16 key when both literal borrowing and short-key scratch space are
disabled. The task can retain one empty vector with at most 4 KiB of capacity.
The buffer stores no live key or guest handle between operations. Writes that
transfer ownership allocate separately. This host storage is outside arena
charges and is independent of property hints, hit rates and descriptor state.

## Instruction addresses

The common lookup resolves the task address to a unit and reads a linked
word. Unit zero borrows its original instructions. Its pool offsets are all
zero. An installed unit transfers its verified word allocation to a linked
image and adjusts pool operands in place before publication. The same
linking rules apply for both diagnostic and default builds. Branches,
registers and local metadata keep their original numbering. Compact literal
operands still use the owning text pool base at lookup. Only standalone
programs can be encoded as RVBC.

## Realm identity

The suspended-realm condition in `is_realm_global` is part of the query's
contract. The caller handles its own global directly. With no other realm
slots the query must return false even for a flagged object or stale handle.
With retained slots it must inspect the flag and reject invalid handles.
Removing the condition changes results. The heap identity test, inherited
global binding tests and cross-realm host tests cover these distinctions.
Inlining leaves both checks intact.

## Pending review

| Location | Dependency and required check |
| --- | --- |
| Direct eval reuse | REVIEW. Recompilation and repeated publication consume the dynamic code grant. Preserve the remaining grant, alias rebinding and encoded byte charge across pauses in repeated_direct_eval_stops_growing_code_storage and cached_eval_checks_encoded_bytes_again_after_pause. |
| Empty and literal eval | REVIEW. Trivia bypasses compilation and detached text or regexp literals avoid retaining code. Require the same admission, fuel and remaining grant as transient_eval_does_not_retain_code before substituting normal publication. |
| Sparse traversal | REVIEW. Forward and reverse hole searches, splice gaps and deletion boundaries use ordered indices. A linear fallback cannot complete maximal sparse arrays within the existing fuel limits. Compare bounded sparse inputs with an independent property walk, including inherited accessors, proxy traps and callback mutations. Keep the maximal-length tests. |
| Numeric list retention | REVIEW. Copying the input before validation exhausts the 560 KiB budget in `invalid_dense_point_does_not_need_an_output_buffer`. The scan switch retains the rooted list. Require a bounded snapshot with equivalent accessor order and error precedence before disabling retention. |
| Compiler property reads | Separate optional literal and small index lowering from required internal module and class operations. |
| Primitive index misses | REVIEW. A bare VM can read a missing primitive index without a realm or heap allocation. Require equivalent zero-budget behavior in absent_primitive_indices_need_no_realm_or_heap and inherited index getters in primitive_method_reads_revalidate_prototype_and_receiver before routing all misses through prototype lookup. |
| Proxy detection outside normalized key traversal | Compare coercion counts and work limits before routing raw keys through proxy lookup. Normalized native name, symbol and named presence guards follow the proxy switch. Raw numeric presence checks and primitive receivers still require a separate audit. |
| JSON segment emission | The no-separator return in `segment` avoids an extra text entry charge even for zero units. `empty_prefix_does_not_require_an_extra_text_entry` reproduces this at the exact output budget. Keep direct emission until a fallback matches admission for root values and empty containers. |
| String prefix storage | Compare alias retention, memory exhaustion and overwrite reuse before disabling prefix storage independently of dispatch. |
| Generator resume and private output batching | Check reentry, native steps and heap exhaustion before isolating the separate service paths. |
| Other layout shortcuts | Audit storage-specific direct access separately from offset hints. Retain structural checks and descriptor semantics. |


A pending entry prevents a claim that all shortcuts in its scope are disabled.

## Callback input retention

The argument elision diagnostic retains surplus arguments and their roots
through the callback. This can exhaust a tight stack budget earlier. Compare
limits independently of successful results. Disable scalar callback execution
as well when measuring guest frame entry.

## Owned sequence input

The adoption switch covers the heap's owned input API. Array conversion now
writes borrowed UTF-16, stored ranges or byte sequences directly. The join
probes exercise the consumer as regression controls only. Verify adoption
itself with `owned_segment_storage_respects_adoption_switch`. Empty segments
advance the cursor without a reservation when no separator is due.

## JSON output and fuel

Disabling direct length or index access also disables whole-array leaf
emission. Disabling plain name enumeration or record runs also disables
whole-record leaf emission. Their batch charges assume the ordinary
per-member state sequence. Compare execution with a single fuel unit
and with a full budget for each configuration separately. Counts across
different configurations can differ.

## Individual checks

Build the normal release adapter and each individual disable feature from
the same source. Run `python -B tools/rvbench.py shortcuts FORWARD` and
repeat with `REVERSE --reverse` in a new directory. Each configuration
compares only two binaries in isolated processes. The default is the numerator.
Use `python -B tools/rvbench.py shortcut-review FORWARD REVERSE` to recompute
both orders from raw records. Additional controls use `--flag FEATURE --extra`
in separate output directories and `--extra FEATURE` for the review.
A neutral result on a miss does not establish that a shortcut is redundant.
Confirm actual eligibility and inspect mixed results at the individual branch
level. Verify observable behavior, resource limits and the fallback separately.
These checks cannot grant external performance credits.

### Deferred review

**REVIEW — short field names.** Keep `disable-name-pairs` independent
of `disable-short-compare`. The former covers full fields and directory
probes, the latter compact records. The indexed hit, miss and deletion
probes include table construction. Check both orders and isolate lookup
cost before deciding whether to remove the one- and two-unit comparisons.

Scalar guest calls and JSON sibling records have mixed measurements.
Keep the default behavior until failed probes, code layout and useful hits
can be separated. Use the individual disable flags for differential runs.
The dispatch-profile call counters are diagnostic only. They count attempts,
body probes, direct commits, body commits (including recursion) and nested
probes. Do not use instrumented binaries for timing.


### Index cursor coverage

The VM calls `load_index_cursor` from `read_direct` and the numeric region
executor. The aggregate disables both entry points through
`disable-direct-properties` and `disable-loop-regions`. The independent
`disable-index-cursor` switch also covers direct heap and property table calls.
It preserves the hint on misses and records the verified position on hits.
The slot hint switch only controls named offsets.

### Bound argument coverage

The borrow switch controls reuse of an existing range when the prefix or
suffix is empty. A merge with both sides present always uses the ordinary
copy loop. Check the numeric and string consumers independently with
`bound-max` and `bound-codes`. Their existing bulk reads must stop at
non-numeric values and preserve coercion order. The aggregate disables
those reads even for merged arguments. The engine test
`merged_arguments_survive_suspension` covers intermediate roots, conversion
effects and lists longer than 255 values.

### Frame collection coverage

The standalone collector uses a bounded register array. It cannot represent
a receiver, constructor target, generator, callback or suspended call root
outside the live registers. The direct VM test
`frame_collection_keeps_context_roots` checks the collector selection and
the lifetime of context-only roots. Allocation scripts are regression
controls only. They do not establish that a collection took place.

## Standalone native access sites

[Access site selection](../foundation/docs/ACCESS_SITES.md) describes the
independent Foundations probes. The engine has no dependency on these sites.
Caller-owned Shape sites guard the layout owner, immutable shape and full
property key. Direct hints verify the live name, prefix, visibility and
write permissions. [Plain Object](../foundation/docs/PLAIN_OBJECT.md) predicts
a single ordinal and checks the current receiver, key and write permissions
without keeping a value or pointer. The plain get and set paths carry no
persistent prediction. Borrowed Array and Map readers recheck the current index
or immediate key. End the borrow to mutate. The ordinary get and set APIs
remain available without site state. The zero-way Shape control and discarded
Direct hints isolate the new entry points. The C feedback adapters are
benchmark code only.
