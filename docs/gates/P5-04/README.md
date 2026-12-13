# P5-04 smoke-test checklists

SDD-02 FR-18: before a release draft is published, each platform passes one
run of its checklist on real hardware, following [docs/install.md](../../install.md)
word for word. These files are the blank templates.

| Checklist | Machine | Package |
| --- | --- | --- |
| [windows-workstation.md](windows-workstation.md) | The Windows workstation, installing over the previous build | NSIS |
| [windows-standard-account.md](windows-standard-account.md) | The same workstation, a standard (non-administrator) local account | NSIS |
| [macos.md](macos.md) | The macOS qualification host | dmg |
| [fedora.md](fedora.md) | The Fedora qualification host | rpm |

How to use them:

- Copy a template for each run and fill it in outside this repository, in the
  workspace's `artifacts/evidence/P5-04/`. Screenshots, command output, host
  lists and account names stay there; do not commit filled checklists, keys,
  tokens, account details or GPU identifiers here.
- Fill every blank. A step that cannot be done is a failure, with a note
  saying why; never leave it empty.
- A platform whose checklist has a failed step leaves the release and is
  marked "source build only" in the README status table. Publish the draft
  for the others only.
- Record every elevation prompt (UAC, a password prompt, `sudo`), including
  none.

`CHK-completion` and `CHK-hosts` are the check commands in SDD-02 §8.
