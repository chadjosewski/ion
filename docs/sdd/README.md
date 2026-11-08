# Herd technical design contracts

These component SDDs belong to `aia-herd`, alongside their implementation. They own requirements, design, tests, technical risks and acceptance criteria. The November 7, 2026 ownership migration preserves the existing SDD and requirement identifiers.

| Contract | Technical scope |
| --- | --- |
| [SDD-01](SDD-01-herd-windows-port.md) | Windows port, process containment, serving, paths and autostart |
| [SDD-02](SDD-02-herd-release-hardening.md) | Cross-platform release hardening, packaging and operational readiness |
| [SDD-03](SDD-03-herd-headless-auth.md) | Headless service, authentication, authorization and audit |
| [SDD-04](SDD-04-herd-vllm-multimodel.md) | vLLM integration and multi-model supervision |

Private program companions with the same filenames own the original §5 work breakdowns, estimates, funding choices, prerequisite checklists, decisions, calendar and historical checkpoints. Obtain the applicable program preconditions before implementation. References to external SDDs identify integration contracts; they do not imply those documents are public or that a proposed change is accepted.

Windows Core is accepted for the source identified in SDD-01. Remaining Full/Extended work and broader native-platform qualification retain their own requirements. Document migration does not implement those features, rerun tests, merge code or publish a release. Product conventions and accepted implementation amendments referenced by SDD-01 take precedence over superseded draft assumptions.

Raw workstation evidence, configuration backups, authorization receipts, personal paths and course planning do not belong in this public repository. The private program owner maintains curated acceptance summaries and a hash-indexed local evidence archive.
