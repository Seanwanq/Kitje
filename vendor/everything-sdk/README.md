# Everything SDK (vendored)

`Everything.c`, `Everything.h` and `everything_ipc.h` from voidtools' Everything SDK
(for Everything 1.4, SDK version 2), unmodified. `build.rs` compiles `Everything.c` into a
static library; kitje declares the functions it uses itself in `src/everything.rs`.

- Copyright (C) 2016–2022 David Carpenter (voidtools), MIT license: see the notice at the top
  of `Everything.c` and `Everything.h`.
- Source: https://www.voidtools.com/support/everything/sdk/ (`Everything-SDK.zip`).
  These copies match the ones in the `everything-sdk-sys` 0.0.3 crate, which kitje used before.
  To update, replace the three files with the ones from a newer `Everything-SDK.zip`.

SHA-256 of the files as vendored:

```
3FAFD71D784B6DC3FD2C632A9BB8C921DA2A1F6A0AFA5DEA1DBEC1334ED7584F  src/Everything.c
09CBE00C0E2B024CE49EC098BACFC4272F1D998F334E19E1D427AA8357D3AF78  include/Everything.h
A9DA767356AD89F676AE142A3FA611F529AE680CF79759170E6C6336D10722C9  ipc/everything_ipc.h
```
