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
  marked "source build only" in the README status table: delete its
  installers from the draft, and its row in `qualification.md` (below) says
  `exception: source build only, approved by <name>`. Publish the draft for
  the others only.
- Record every elevation prompt (UAC, a password prompt, `sudo`), including
  none.

## Promoting the draft

The release workflow attaches `qualification.md` to the draft. It lists each
installer with its SHA-256, and one empty row per required environment:
Windows standard account (clean, no developer tools), Windows administrator,
Ubuntu GNOME (deb: terminal install, start from the app menu, user service),
Fedora (rpm) and macOS (dmg). The Windows rows are the two Windows
checklists; the Ubuntu row has no template yet and follows the Debian and
Ubuntu steps of [docs/install.md](../../install.md).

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
