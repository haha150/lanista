# Lanista templates

Windows templates that do not expire. Like the Linux templates they **download everything themselves**,
straight from Microsoft, and check it against a fixed checksum. Windows is installed but **not
activated**: use your own licenses.

They are on every server, from [lanista-server/packer](../lanista-server/packer). This directory has what generates them.

| Template | Downloads | How it becomes a non-evaluation version |
|---|---|---|
| `win11-25h2-x64-pro` | Windows 11 ISO (all consumer editions) | the ISO contains Pro |
| `win11-25h2-x64-enterprise-full` | the same ISO | installs Pro and changes it to Enterprise during the build |
| `win10-22h2-x64-pro` | Windows 10 ESD file, the one Microsoft's Media Creation Tool uses | the file contains Pro; the Lanista server makes an ISO of it |
| `win10-22h2-x64-enterprise-full` | the same file | installs Pro and changes it to Enterprise during the build |
| `win2019-server-x64-standard` | Server 2019 evaluation ISO | converted during the build |
| `win2022-server-x64-standard`, `-datacenter` | Server 2022 evaluation ISO | converted during the build |
| `win2025-server-x64-standard`, `-datacenter` | Server 2025 evaluation ISO | converted during the build |

Microsoft offers Windows 10 and 11 Enterprise for download only as an evaluation version, hence the way through Pro. There is no
Enterprise edition of Windows Server: Datacenter is the largest one.

The conversion of Windows Server is the one [Microsoft documents](https://learn.microsoft.com/windows-server/get-started/upgrade-conversion-options)
(`DISM /Set-Edition`). The build fails if the result is still an evaluation version.

Status: on 2026-12-22, `win11-25h2-x64-pro`, `win10-22h2-x64-pro`, `win2022-server-x64-datacenter` and
`win2025-server-x64-datacenter` were downloaded, installed and put through every build step in a VM, without Proxmox
(`test/lab/windows_template.sh`). The Standard templates and Windows 11 Enterprise passed the same test with older VirtIO
drivers. On 2026-12-23 all seven were built through Proxmox on a real server, and ranges were deployed from them
(`make test-templates`).

## Use

```bash
lanista templates build -n win11-25h2-x64-pro-template
```

Building needs about 6 GB for the ISO on the ISO storage. The first Windows 10 build also needs 12 GB
of free space there while the ISO is made (5 GB afterwards).

**With your own ISO** (volume license media, another language, no internet access):

```bash
lanista templates iso upload ~/Downloads/Win11_25H2_English_x64.iso      # admin
lanista templates build -n win11-25h2-x64-pro-template \
  --var iso_file=local:iso/Win11_25H2_English_x64.iso \
  --var product_key=XXXXX-XXXXX-XXXXX-XXXXX-XXXXX     # your key; or "" to leave it out
```

Every variable at the top of a template's `.pkr.hcl` can be set per build with `--var KEY=VALUE` or
`--var-file FILE` (KEY=VALUE lines). The server only rejects variables it sets itself (Proxmox
connection, storage, `vm_name`).

**Which edition is on my ISO?** On any Windows machine:
`dism /Get-WimInfo /WimFile:D:\sources\install.wim` (or `install.esd`). Use the index or name with
`--var image_key=/IMAGE/INDEX --var image_value=<n>`.

**Product keys.** The client defaults are Microsoft's public *generic* keys: they pick the edition but
do not activate. The defaults of Windows 11 Enterprise and Windows Server are Microsoft's public KMS client setup keys (GVLKs):
the conversion needs one, and they do not activate either. Lanista does not ship or set up
any activation mechanism: activate with your own licensing.

## Editing

The Windows directories are **generated**: edit `templates/_generator/` (the `.in` sources, `generate.py`,
or the shared `iso/` and `scripts/`), then run `make templates`. `make lint` fails if a generated
directory does not match its generator, and renders every `Autounattend.xml.pkrtpl` with Packer (with
and without a product key) to check it is valid XML.

## Testing

| Level | Command | What it proves |
|---|---|---|
| L0 | `make lint-templates lint-packer` | generated = generator; `packer fmt`/`validate`; answer files render to valid XML |
| net | `make check-downloads` | every template download URL (Debian, Kali, virtio drivers) still resolves (weekly in CI) |
| VM | `test/lab/windows_template.sh <template>` | installs Windows from the template in a VM and runs every build step, without Proxmox (docker, KVM, 14 GB RAM) |
| L6 | `make test-templates TEMPLATE=all` | builds, deploys one VM per built template, and checks the guest's `EditionID` is the promised one and not `*Eval`; then builds an AD domain (`test/fixtures/ranges/ad-noneval.yml`) from them |

## Provenance and license

Based on `win11-25h2-x64-enterprise` from the template collection of Bad Sector Labs (AGPL-3.0), and changed
since 2026. Most `iso/` and `scripts/` files are copies from that collection. Like the rest of Lanista, these
templates are licensed under AGPL-3.0 (see `/LICENSE`).
