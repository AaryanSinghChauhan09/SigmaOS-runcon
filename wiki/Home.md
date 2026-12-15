# SigmaOS-runcon

`SigmaOS-runcon` is a byte-faithful Rust port of the `runcon(1)`
command from GNU coreutils 9.4: run a program in a different SELinux
security context.

## What it does

`runcon CONTEXT COMMAND [args]` or
`runcon [ -c ] [-u USER] [-r ROLE] [-t TYPE] [-l RANGE] COMMAND [args]`

Supported surface:

- **Context operand** — complete security context passed to
  `context_new(3)`.
- **Modifier form** — `-u/--user`, `-r/--role`, `-t/--type`,
  `-l/--range` applied to the current context via
  `context_*_set(3)` (GNU order: user, type, range, role);
  `-c/--compute` runs `security_compute_create(3)` on the
  command's file context first.
- **Print mode** — with neither CONTEXT nor COMMAND (zero operands
  after option parsing, modifiers or not), prints the current
  context via `getcon(3)`.
- **Execution** — `setexeccon(3)` then `execvp`, or `execv` when
  `-c` was given; exit statuses 125/126/127 per GNU.
- **CLI** — `getopt_long("+r:t:u:l:c")` emulation: POSIX `+`
  ordering (stops at first operand), unique-prefix long options,
  ambiguity/`doesn't allow an argument`/`requires an argument`
  diagnostics, duplicate-option errors (`multiple roles` etc.),
  GNU 9.4 `--help`/`--version` text.
- **libselinux FFI** — direct `extern "C"` bindings; `build.rs`
  links against `libselinux.so.1` (no `-dev` symlink needed).

## Verification

Differential-tested byte-identical vs GNU runcon 9.4: 37-case
option matrix plus a 400-case randomized option fuzzer — all
stdout/stderr/exit-status identical. On non-SELinux kernels every
context-setting path converges on `runcon may be used only on a
SELinux kernel` exactly like GNU.

## Build

```sh
cargo build --release   # requires libselinux at build time
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```
