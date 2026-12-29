# Nearest value of PostgreSQL float text

PostgreSQL results use the text format unless a caller asks for binary. The
package converted `float4` and `float8` text by adding each digit times a power
of ten, so the result was often not the nearest value: `0.3`, `0.6` and `0.7`
arrived as `0.30000000000000004`, `0.6000000000000001` and
`0.7000000000000001`. The server sends the digits which identify the value, so
the value it holds can always be restored. This is a defect, found while Plan
391 was measured.

Two package-internal runtime entries, `align_rt_f32_text_read` and
`align_rt_f64_text_read`, check the grammar and use the integer conversion that
JSON and CSV already use. `float4` is rounded once, to `f32`. The package keeps
`NaN`, the infinities and the limit of 128 bytes. A number beyond the finite
range is now a row error; the server sends none.

| Boundary | Owner |
| --- | --- |
| Grammar, ties, range, null and negative length; equal to Rust `parse` | `float_text_read_matches_the_nearest_value` |
| 5,000 `float8` and `float4` values equal to the bits the server states | `postgres_required_float_text_preserves_finite_extremes` |
| Registry, declarations and exports | the runtime ABI owners of `align_codegen_llvm` and `align_runtime` |

## Decision

Keep. It costs no time: `next` over rows with one `float8` takes 150 to 160 ns
before and after.
