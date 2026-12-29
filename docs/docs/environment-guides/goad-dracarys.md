<!-- nav -->
[Docs](../../README.md) › [Ready-made labs](README.md) › Game of Active Directory (GOAD) - DRACARYS
<!-- /nav -->

# Game of Active Directory (GOAD) - DRACARYS

> [!TIP]
> **Props!**
>
> Huge shout out to [@M4yFly](https://twitter.com/M4yFly) for all the hard work to create GOAD DRACARYS!

## Description from GOAD

- DRACARYS is written as a training challenge where GOAD was written as a lab with a maximum of vulns.

- You should find your way in to get domain admin on the domain `dracarys.lab`

- Using vagrant user is prohibited of course ^^

- Starting point is on lx01 : `<ip_range>.12`

- Obviously do not cheat by looking at the passwords and flags in the recipe files, the lab must start without user to full compromise.

### 1. Add the Windows 2025 & Ubuntu 24.04 templates to Lanista

```bash
lanista source add community --templates win2025-server-x64-tpm-template,ubuntu-24.04-x64-server-template
[INFO]  Source 'JD-community' installed successfully.
lanista templates build
[INFO]  Template building started - this will take a while. Building 1 template(s) at a time.
# Wait until the templates finish building, you can monitor them with `lanista templates logs -f` or `lanista templates status`
lanista templates list
+----------------------------------------+-------+
|                TEMPLATE                | BUILT |
+----------------------------------------+-------+
| debian-13-x64-server-template          | TRUE  |
| debian-12-x64-server-template          | TRUE  |
| kali-x64-desktop-template              | TRUE  |
| win11-25h2-x64-pro-template            | TRUE  |
| win2022-server-x64-standard-template   | TRUE  |
| win2025-server-x64-tpm-template        | TRUE  |
| ubuntu-24.04-x64-server-template       | TRUE  |
+----------------------------------------+-------+
```

### 2. On the Lanista host, clone and setup the GOAD project

> [!TIP]
> By default, GOAD will use Lanista to create a new users (`GOADxxxx`) for each new lab. If you want to use a specific name/user:
> 1. Create the user with Lanista
> 2. Set the API key for that user
> 3. Disable impersonation by setting `use_impersonation = no` in `~/.goad/goad.ini`
>
> GOAD will deploy to whatever user you currently "are" (based on exported Lanista API key).


```bash
git clone https://github.com/Orange-Cyberdefense/GOAD.git
cd GOAD
sudo apt install python3.11-venv || sudo apt install python3.13-venv
export LANISTA_API_KEY='myapikey'  # put your Lanista admin api key here
# GOAD calls its Lanista provider "ludus" and looks for a command with that name
mkdir -p ~/.goad/bin && ln -sf "$(command -v lanista)" ~/.goad/bin/ludus
export PATH="$HOME/.goad/bin:$PATH" LUDUS_VERSION=2
./goad.sh -p ludus
GOAD/ludus/local > check
GOAD/ludus/local > set_lab DRACARYS # GOAD/GOAD-Light/NHA/SCCM/DRACARYS
GOAD/ludus/local > install
```

> [!NOTE]
> If you get an error at step `TASK [linux/add_linux_to_domain : Join Realm` with error `Couldn't set password for computer account: SYRAX$: Message stream modified` you must update your domain controller.
>
> ```
> lanista -r DRACARYS2b5eca testing update -n DRACARYS2b5eca-DC01
> # Wait for it to finish (30+ minutes)
> lanista -r DRACARYS2b5eca range logs -f
> ```
>
> This error is caused by [this bug](https://github.com/SSSD/sssd/issues/7751) in Windows which was fixed in the September 2025 cumulative update. Once the DC is updated, you can run `install` inside of the `goad.sh` script again and it will complete.

Now you wait. `[WARNING]` lines are ok, and some steps may take a long time, don't panic!

This will take some time (~30 minutes on decent hardware). You'll know it is done when you see:

```
[*] Lab successfully provisioned in XX:YY:ZZ
```

### Optional: Add a Kali VM

```
lanista --user DRACARYS2b5eca range config get > config.yml # Replace DRACARYS2b5eca with your GOAD UserID
vim config.yml # Edit the file to add a Kali VM (see below)
lanista --user DRACARYS2b5eca range config set -f config.yml
lanista --user DRACARYS2b5eca range deploy -t vm-deploy
# Wait for the deployment to finish
lanista --user DRACARYS2b5eca range logs -f
# Deploy the Kali VM
lanista --user DRACARYS2b5eca range deploy --limit localhost,DRACARYS2b5eca-kali
```

The added Kali VM should look like this at the end of the `lanista:` block:

```yaml
  - vm_name: "{{ range_id }}-kali"
    hostname: "{{ range_id }}-kali"
    template: kali-x64-desktop-template
    vlan: 10
    ip_last_octet: 99
    ram_gb: 4
    cpus: 4
    linux: true
    testing:
      snapshot: false
      block_internet: false
```

### 3. Snapshot VMs

Take snapshots via the proxmox web UI or SSH run the following lanista command:

```bash
lanista --user DRACARYS2b5eca snapshot create clean-setup -d "Clean GOAD DRACARYS setup after ansible run"
```

### 4. Hack!

With your WireGuard connected on a client machine (your laptop, etc.), access your Kali machine (if you deployed one) at `https://10.RANGENUMBER.10.99:8444` using the creds `kali:password`. Or you can access the lab directly from your client machine with WireGuard connected and attack the 10.RANGENUMBER.10.X subnet.

<!-- nav -->
---

← [Game of Active Directory (GOAD) - SCCM](goad-sccm.md) · [All pages](../../README.md) · [Elastic Security Lab](elastic.md) →
<!-- /nav -->
