# P5-04 smoke-test checklists

SDD-02 FR-18: before a release draft is published, each platform passes one
run of its checklist on real hardware (the clean Windows PC may be a virtual
machine, but not Windows Sandbox), following [docs/install.md](../../install.md) word
for word. These files are the blank templates; each fills one row of the
release's `qualification.md` (below).

| Checklist | Machine | Package | `qualification.md` row |
| --- | --- | --- | --- |
| [windows-clean.md](windows-clean.md) | A Windows 11 PC or VM that never had ion, developer tools or the VC++ runtime, with Microsoft Defender at its normal settings | NSIS | Windows, clean PC |
| [windows-standard-account.md](windows-standard-account.md) | The Windows workstation, a standard (non-administrator) local account | NSIS | Windows, standard account on the workstation |
| [windows-workstation.md](windows-workstation.md) | The Windows workstation, installing over the previous build | NSIS | Windows, administrator on the workstation |
| [ubuntu-gnome.md](ubuntu-gnome.md) | An Ubuntu GNOME desktop: the deb installed with `apt` in a terminal, started from the app menu, with the user service | deb | Ubuntu GNOME |
| [fedora.md](fedora.md) | The Fedora qualification host | rpm | Fedora |
| [macos.md](macos.md) | The macOS qualification host | dmg | macOS |

How to use them:

- Copy a template for each run and fill it in outside this repository, in the
  workspace's `artifacts/evidence/P5-04/`. Screenshots, command output, host
  lists and account names stay there; do not commit filled checklists, keys,
  tokens, account details or GPU identifiers here.
- Fill every blank. A step that cannot be done is a failure, with a note
  saying why; never leave it empty. One exception: a clean-PC run stopped
  because its first part found a VC++ runtime, developer tools, an earlier ion
  or Defender not at its normal settings, or because a PC without an NVIDIA GPU
  cannot run the server in its last part, is invalid, not a failure. Record what
  was found and repeat the run on a clean machine; its row is filled only from
  that run.
- An alert of Microsoft Defender about ion fails the Windows row it happens in.
  Do not add an exception, restore the file or repeat the run until it is quiet.
- A platform whose checklist has a failed step leaves the release and is
  marked "source build only" in the README status table: delete its
  installers from the draft. Its rows in `qualification.md` say
  `exception: source build only, approved by <name>`, and its installer's
  name in the Installers table gets `(removed from the draft)`;
  `SHA256SUMS.txt` stays as it is. The three Windows rows share one
  installer, so a failed Windows row removes it and makes all three Windows
  rows that exception. Publish the draft for the others only.
- Record every elevation prompt (UAC, a password prompt, `sudo`), including
  none.

## Promoting the draft

The release workflow attaches `qualification.md` to the draft. It lists each
installer with its SHA-256, and one empty row per checklist in the table
above, naming the checklist that fills it.

Fill a row only from a run on the installer downloaded from this draft whose
SHA-256 equals the file's: write `pass`, `fail`, or `exception: <reason>,
approved by <name>`, the first 12 characters of the SHA-256 the run checked,
and the date (UTC). The filled checklist and its evidence stay outside this
repository. Replace the draft's copy with the filled one:

```sh
gh release download vX.Y.Z --pattern qualification.md
# fill in the rows
gh release upload vX.Y.Z qualification.md --clobber
```

Publish the draft only when every row says `pass` or names an approved
exception, for the digests in this file. A result for another version, or
for an installer with another digest, never counts: a new tag run writes a
new file with empty rows.

`CHK-completion` and `CHK-hosts` are the check commands in SDD-02 §8.
