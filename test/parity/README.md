# The whole API without a server, and two versions compared

`run.sh` starts one server program in a container without any network: twice, as root and as `lanista`, like on a real server. Around it are a
pretend Proxmox (`container/pve.py`), stand-ins for the programs it starts (`standin.py`), and small services (`services.py`: Headscale,
Guacamole, a website). `player.py` sends the requests of `scenario/*.txt` and writes down answers, calls to Proxmox, started programs, the
database and all files. `compare.py` shows how two such runs differ. It needs Docker and Python 3; the first run builds a small image, which
needs the network.

    make build-inventory                              # the servers use the inventory program and playbooks of this checkout
    test/parity/run.sh path/to/old-server /tmp/old    # about 3 minutes, a new directory each time
    test/parity/run.sh path/to/new-server /tmp/new
    test/parity/compare.py /tmp/old /tmp/new          # exit code 0: the same, except for accepted-differences.txt
    PARITY_ONLY=04,05 test/parity/run.sh ...          # only these files, after 00 and 01. 10 needs 03,04,05,08

- **Coverage:** a full run ends with a list of all routes of `crates/lanista-api/src/routes.rs` and fails when one was not called or never worked
  (`coverage.py`; routes that cannot work here stand there with the reason).
- **Differences that are meant to be** go into `accepted-differences.txt`, with a reason. Those in it now are between the Go version (branch `go`) and the Rust one.
- Two runs of the same program must be equal: check that first when something looks strange. `python3 -m unittest test_compare` tests the
  rules of the comparison. The output has made-up keys and passwords only.

## What the comparison replaces

Record IDs become the name of their record; keys, hashes and other random values are left out, but the same
value must still stand in the same places. Times become their form: those of records must have exactly three digits of parts of a second, those in
RFC 3339 form may have fewer, because the Go version left out zeros at the end. `null` and `[]` are equal. The order of calls counts, with these exceptions:

- `parallel` blocks and steps with `racy`: any order.
- `wait` and `restart` (work in the background): the order counts per VM and per program, not between them.
- One request for the power or the snapshots of several VMs: the order counts for each VM.

Records from `/api/collections/...` have no order without `?sort=`, which the Rust version does not have.

The Go version has a race when a template build is aborted: two threads finish the same log, so it ends as `aborted` or `failure`, sometimes with a second file.
`compare.py` puts this right for Go only. Rust must end with `aborted` and one file.

## Scenario files

They run in the order of their names and share one server. A step is `who METHOD /path [JSON]`. `who` is a key that an earlier step saved
(`root`, `admin`, `alice`, `bob`, `mgr`, `nora`, `short`, `wrong`), `nobody` for none, `alice+token` for the token of a sign-in, `admin@admin` for
the admin port. Options stand below, with two spaces:

| Option | |
|---|---|
| `save NAME = path.in.0.answer` | later steps use it as `${NAME}` |
| `header X = Y`, `form K = V` | |
| `file FIELD = tar:folder as name.tar` | from `fixtures/`; also `targz:`, `contents:`, `zip:`, `outside:`, `link:` (`outsidetar:`, `linktar:` without gzip), `text:`, `zeros:N` |
| `data = ...` | the same as a raw body |
| `until path = value` | repeats the request until then, 30 seconds at most |
| `nowait` | does not wait until the server is at rest |

Other steps: `wait` (until no range changes and no log is open), `restart {config}`, `parallel` with steps below it, `websocket /path [text]`,
`pve COMMAND JSON` (changes the pretend Proxmox, see its `/_ctl`), `command JSON` (makes a stand-in fail or take long), `sql`, `sql_check SELECT` (records the first column), `sleep`, `sh`.
