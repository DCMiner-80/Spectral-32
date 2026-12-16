# Plan

1. [done] Open and inspect the supplied firmware image — Opened the 9.0 binary, searched relevant UI strings and checked their code references.
2. [done] Attempt Thumb-aware function decompilation — Requested entry pseudocode and traced relevant strings; current Ghidra cache is missing its program and fallback is unreliable.
3. [done] Record verified image values and align the validator test — Documented the actual vector table words and used them as a validator test fixture without hard-coding image-specific requirements.
4. [done] Rebuild and verify Spectral-32 — Offline tests/build and Craft Anything's build/screenshot checks passed; mechanics runtime behavior remains unmeasured.
