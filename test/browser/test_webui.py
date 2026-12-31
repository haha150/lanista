"""Browser tests of the web UI against a real Lanista server.

    make test-browser                  every page, both themes, a phone, the range builder
    make test-browser DEPLOY=1         also deploys the range that was built, uses its VMs in the browser, and deletes it
    make test-browser DEPLOY=windows   the same, plus remote desktop on a Windows VM (needs win11-25h2-x64-pro-template)

Needs LANISTA_URL and LANISTA_API_KEY of an admin. The tests make a user of their own (E2EWEB) and remove it.
Screenshots go to test/out/browser/. Each test is a function whose name starts with test_.
"""
import io
import json
import os
import pathlib
import re
import subprocess
import sys
import tarfile
import tempfile
import time
import traceback
import zipfile

from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parents[2]
OUT = ROOT / "test/out/browser"
URL = os.environ.get("LANISTA_URL", "").rstrip("/")
CLI = os.environ.get("LANISTA_CLI") or str(ROOT / "dist/lanista")
USER, EMAIL, PASSWORD = "E2EWEB", "e2eweb@example.com", "Test-pass-E2EWEB"
DEPLOY = os.environ.get("DEPLOY", "") not in ("", "0")
WINDOWS = os.environ.get("DEPLOY") == "windows"
PAGES = "range connect screens ranges builder config network tailnets blueprints roles templates snapshots antisandbox golden exercises user groups".split()

# Every visible text whose contrast with what is behind it is below 4.5:1 (WCAG AA)
CONTRAST = """()=>{const c=document.createElement('canvas').getContext('2d',{willReadFrequently:true});
const read=()=>[...c.getImageData(0,0,1,1).data];const paint=s=>{c.fillStyle=s;c.fillRect(0,0,1,1)};
const lum=a=>{const f=a.slice(0,3).map(v=>{v/=255;return v<=.03928?v/12.92:((v+.055)/1.055)**2.4});return .2126*f[0]+.7152*f[1]+.0722*f[2]};
const bad={};for(const e of document.querySelectorAll('body *')){
 if(![...e.childNodes].some(n=>n.nodeType==3&&n.textContent.trim())||!e.offsetParent||e.closest(':disabled'))continue;
 const chain=[];for(let p=e;p;p=p.parentElement)chain.unshift(getComputedStyle(p).backgroundColor);
 c.clearRect(0,0,1,1);chain.forEach(paint);const bg=lum(read());paint(getComputedStyle(e).color);const fg=lum(read());
 const r=(Math.max(bg,fg)+.05)/(Math.min(bg,fg)+.05);if(r<4.5)bad[e.tagName+' '+e.textContent.trim().slice(0,30)]=+r.toFixed(2)}
return bad}"""


def cli(*args, key=None, check=True):
    env = dict(os.environ, **({"LANISTA_API_KEY": key} if key else {}))
    r = subprocess.run([CLI, "--url", URL, *args], env=env, capture_output=True, text=True, timeout=600)
    if check and r.returncode:
        raise RuntimeError(f"lanista {' '.join(args)}: {r.stderr or r.stdout}")
    return r.stdout


class Site:
    """A signed-in browser. Errors in the page's scripts fail the test that caused them."""

    def __init__(self, browser, **options):
        options.setdefault("viewport", {"width": 1280, "height": 900})
        self.page = browser.new_context(ignore_https_errors=True, **options).new_page()
        self.page.set_default_timeout(30000)
        self.errors, self.dialogs = [], []
        self.page.on("pageerror", lambda e: self.errors.append(str(e)))
        self.page.on("dialog", lambda d: (self.dialogs.append(d.message), d.accept()))

    def sign_in(self, user=USER, password=PASSWORD):
        self.page.goto(URL + "/ui/")
        fields = self.page.locator("input")
        fields.nth(0).fill(user)
        fields.nth(1).fill(password)
        self.page.locator("button[type=submit]").first.click()
        return self

    def sign_in_as_admin(self):
        settings = json.dumps({"baseUrl": "", "apiKey": os.environ["LANISTA_API_KEY"]})
        self.page.add_init_script(f"localStorage.setItem('lanista.settings', {json.dumps(settings)})")
        self.page.goto(URL + "/ui/")
        self.page.locator(".sidebar").wait_for()
        return self

    def open(self, name):
        self.page.goto(f"{URL}/ui/#/{name}")
        self.page.wait_for_timeout(300)
        self.page.wait_for_function("!document.body.innerText.includes('Loading…')")

    def shot(self, name):
        self.page.screenshot(path=OUT / f"{name}.png")

    def close(self):
        self.page.context.close()
        assert not self.errors, f"script errors: {self.errors}"


def test_sign_in(browser, key):
    s = Site(browser)
    s.sign_in(password="wrong-password")
    s.page.locator(".alert, [role=alert]").first.wait_for()
    s.sign_in()
    s.page.locator(".sidebar").wait_for()
    s.close()


def test_every_page_in_both_themes(browser, key):
    problems = {}
    for scheme in ("light", "dark"):
        s = Site(browser, color_scheme=scheme).sign_in()
        s.page.locator(".sidebar").wait_for()
        for name in PAGES:
            s.open(name)
            s.shot(f"{scheme}-{name}")
            if low := s.page.evaluate(CONTRAST):
                problems[f"{scheme} {name}"] = low
            if s.page.locator("text=/undefined|\\[object Object\\]|NaN/").count():
                problems[f"{scheme} {name} text"] = "undefined, NaN or [object Object] on the page"
        s.close()
    assert not problems, json.dumps(problems, indent=1)


def test_theme_switch_is_remembered(browser, key):
    s = Site(browser, color_scheme="dark").sign_in()
    s.page.locator(".sidebar").wait_for()
    s.page.locator(".card").first.wait_for()
    background = lambda: s.page.evaluate("getComputedStyle(document.querySelector('.card')).backgroundColor")
    dark = background()
    s.page.click("[aria-label=Light]")
    light = background()
    s.page.reload()
    s.page.locator(".card").first.wait_for()
    assert background() == light != dark
    s.page.click('[aria-label="Same as computer"]')
    assert background() == dark
    s.close()


def test_phone(browser, key):
    s = Site(browser, viewport={"width": 390, "height": 800}).sign_in()
    s.page.click("[aria-label=Menu]")
    s.shot("phone-menu")
    s.page.locator(".sidebar >> text=Snapshots").click()
    s.page.locator(".sidebar").wait_for(state="hidden")
    wide = s.page.evaluate("document.documentElement.scrollWidth - innerWidth")
    assert wide <= 0, f"the page is {wide} pixels wider than the phone"
    s.close()


def test_roles(browser, key):
    """Add a role from Ansible Galaxy and one from a file, see them in the builder's list, and remove them."""
    s = Site(browser).sign_in()
    p = s.page
    p.locator(".sidebar").wait_for()
    s.open("roles")
    row = lambda name: p.locator("tr", has=p.locator("td", has_text=re.compile("^" + re.escape(name) + "$")))
    p.fill('[aria-label="Name or URL"]', "geerlingguy.ntp")
    p.fill("[aria-label=Version]", "4.0.0")
    p.locator("button", has_text=re.compile("^Add$")).click()
    row("geerlingguy.ntp").wait_for(timeout=120000)
    assert "4.0.0" in row("geerlingguy.ntp").inner_text()

    archive = io.BytesIO()
    with tarfile.open(fileobj=archive, mode="w:gz") as tar:
        for name, text in {"meta/main.yml": "galaxy_info:\n  author: test\n  description: test\n  license: MIT\n  min_ansible_version: '2.10'\ndependencies: []\n", "tasks/main.yml": "[]\n"}.items():
            info = tarfile.TarInfo("e2e_uploaded/" + name)
            info.size = len(text)
            tar.addfile(info, io.BytesIO(text.encode()))
    p.set_input_files('input[aria-label="Upload a .tar.gz"]', {"name": "e2e_uploaded.tar.gz", "mimeType": "application/gzip", "buffer": archive.getvalue()})
    row("e2e_uploaded").wait_for(timeout=120000)
    s.shot("roles-added")
    assert "geerlingguy.ntp" in cli("ansible", "role", "list", key=key)
    p.click("text=Used by Lanista itself")
    assert row("ansible.windows").locator("button").count() == 0, "what Lanista needs must not have a Remove button"

    for name in "geerlingguy.ntp", "e2e_uploaded":
        row(name).locator("text=Remove").click()
        row(name).wait_for(state="detached", timeout=60000)
    assert "e2e_uploaded" not in cli("ansible", "role", "list", key=key)
    s.close()


def test_own_template(browser, key):
    """Add a template from a folder on this computer, and delete it."""
    s = Site(browser).sign_in()
    p = s.page
    p.locator(".sidebar").wait_for()
    s.open("templates")
    with tempfile.TemporaryDirectory() as tmp:
        folder = pathlib.Path(tmp) / "e2e-web"
        (folder / "http").mkdir(parents=True)
        (folder / "http/preseed.cfg").write_text("# nothing\n")
        p.set_input_files('input[aria-label="Add your own template"]', folder)
        p.locator("text=e2e-web has no Packer file").wait_for()
        (folder / "e2e-web.pkr.hcl").write_text('variable "vm_name" {\n  type    = string\n  default = "e2e-web-template"\n}\n')
        p.set_input_files('input[aria-label="Add your own template"]', folder)
        row = p.locator("tr", has_text="e2e-web-template")
        row.wait_for()
    assert "e2e-web-template" in cli("templates", "list", key=key)
    row.locator("text=Delete").click()
    row.wait_for(state="detached")
    s.close()


def test_iso_files(browser, key):
    """An admin uploads an ISO file, bigger than one piece of the upload, and deletes it. Others only see the list."""
    s = Site(browser).sign_in_as_admin()
    p = s.page
    s.open("templates")
    row = p.locator("tr", has_text="e2e-web.iso").first
    with tempfile.TemporaryDirectory() as tmp:
        iso = pathlib.Path(tmp) / "e2e-web.iso"
        iso.write_bytes(os.urandom(40_000_000))
        p.set_input_files('input[aria-label="Upload a file"]', iso)
        row.wait_for(timeout=120000)
    assert "40 MB" in row.inner_text(), row.inner_text()
    s.shot("isos")
    other = Site(browser).sign_in()
    other.page.locator(".sidebar").wait_for()
    other.open("templates")
    other.page.locator("text=Only admins can add and delete them").wait_for()
    other.close()
    row.locator("text=Delete").click()
    row.wait_for(state="detached")
    s.close()


def test_limits(browser, key):
    """An admin sets a user's and a group's limit, and removes them."""
    cli("groups", "delete", "e2eweb", check=False)
    cli("groups", "create", "e2eweb")
    s = Site(browser).sign_in_as_admin()
    p = s.page

    def set_ram(name, value):
        field = p.locator(f'[aria-label="RAM (GB) for {name}"]')
        field.fill(value)
        save = p.locator("tr", has=field).locator("text=Save")
        # The button is also disabled while it saves
        with p.expect_response(lambda r: "/quotas" in r.url and r.request.method != "GET"):
            save.click()
        p.wait_for_function("b => b.disabled", arg=save.element_handle())

    try:
        s.open("groups")
        set_ram("e2eweb", "9")
        cli("groups", "add", "user", USER, "e2eweb")
        s.open("admin")
        assert p.locator(f'[aria-label="RAM (GB) for {USER}"]').get_attribute("placeholder") == "9 (group)"
        set_ram(USER, "7")
        s.shot("limits")
        limit = lambda: json.loads(cli("quotas", "view", "--json", key=key))["limitRAM"]
        assert limit() == 7
        set_ram(USER, "")
        assert limit() == 9
    finally:
        cli("groups", "delete", "e2eweb")
    s.close()


def test_alerts_and_activity(browser, key):
    """The disks, an address that does not work, and what the log says about a change."""
    cli("range", "config", "rm-vm", "--all", key=key)
    s = Site(browser).sign_in_as_admin()
    p = s.page
    s.open("admin")
    alerts = p.locator(".card", has=p.locator("h2", has_text=re.compile("^Alerts$")))
    alerts.locator("td", has_text="the system").wait_for()
    alerts.locator("input").fill("https://127.0.0.1:1/secret")
    alerts.locator("button", has_text="Test and add").click()
    alerts.locator("text=the test message did not arrive").wait_for()
    activity = p.locator(".card", has=p.locator("h2", has_text=re.compile("^Activity$")))
    activity.get_by_label("Range ID").fill("nothing")
    activity.locator("button", has_text="Filter").click()
    activity.locator("text=Nothing yet").wait_for()
    activity.get_by_label("Range ID").fill("")
    activity.locator("button", has_text="Filter").click()
    activity.locator("td", has_text="changed the config").first.wait_for()
    alerts.scroll_into_view_if_needed()
    s.shot("alerts")
    s.close()


def test_git_server(browser, key):
    """Without a Git server: the admin sees that it can be deployed, and nobody else sees it."""
    s = Site(browser).sign_in_as_admin()
    p = s.page
    s.open("admin")
    card = p.locator(".card", has=p.locator("h2", has_text=re.compile("^Git server")))
    card.locator("text=not installed").wait_for()
    assert card.locator("button", has_text="Deploy").is_enabled()
    assert card.locator("button", has_text="Remove").count() == 0
    assert card.locator("button", has_text="Update to").count() == 0
    card.scroll_into_view_if_needed()
    s.shot("git-admin")
    # With one that has an old GitLab, as the server would say it
    status = {"state": "running", "version": "19.6.4", "newVersion": "19.6.5", "error": "", "url": "https://git.example.com/",
              "account": "", "lastSync": "", "accounts": 1, "groups": 0}
    asked = []
    p.route("**/api/v2/git", lambda r: r.fulfill(json=status))
    p.route("**/api/v2/git/deploy", lambda r: (asked.append(r.request.post_data_json), r.fulfill(status=202, json={"result": "Git server deploy started"})))
    s.open("connect")
    s.open("admin")
    card.locator("text=GitLab 19.6.5 is available").wait_for()
    card.scroll_into_view_if_needed()
    s.shot("git-update")
    card.locator("button", has_text="Update to 19.6.5").click()
    card.locator("text=Git server deploy started").wait_for()
    assert asked == [{"update": True}] and "GitLab 19.6.5" in s.dialogs[-1], (asked, s.dialogs)
    p.unroute("**/api/v2/git")
    p.unroute("**/api/v2/git/deploy")
    s.open("connect")
    p.locator("h2", has_text="1. Connect your device").wait_for()
    assert p.locator("h2", has_text="Git server").count() == 0
    # Somebody whom the Git server sent here gets a clear answer, and no other site
    p.goto(URL + "/ui/#/git?to=//evil.example")
    p.locator("text=The Git server is not running").wait_for()
    s.shot("git-closed")
    s.close()


def test_signup(browser, key):
    """An admin makes a link; somebody signs up with it on a phone, is rejected, tries again, and signs in."""
    admin = Site(browser).sign_in_as_admin()
    a = admin.page
    admin.open("admin")
    card = lambda title: a.locator(".card", has=a.locator("h2", has_text=re.compile(f"^{title}$")))
    links, waiting = card("Invite links"), card("Waiting for approval")
    assert waiting.count() == 0
    links.locator("[aria-label='Name of the link']").fill("e2e-link")
    links.get_by_label("People").fill("5")
    links.get_by_label("Valid for").select_option("7d")
    links.locator("summary").click()
    links.get_by_label("RAM (GB)").fill("16")
    assert links.get_by_label("An admin must approve").is_checked()
    links.locator("button", has_text="Make link").click()
    row = links.locator("tr", has_text="e2e-link")
    row.locator("text=0 of 5").wait_for()
    row.locator("text=16 GB RAM").wait_for()
    row.scroll_into_view_if_needed()
    admin.shot("invite-link")
    link = row.locator("button", has_text="Copy link").get_attribute("aria-label").removeprefix("Copy link ")
    assert link.startswith(URL + "/ui/#/signup/"), link

    s = Site(browser, viewport={"width": 390, "height": 800})
    p = s.page
    p.goto(URL + "/ui/#/signup/nothing.atall")
    p.locator("text=This link does not work").wait_for()

    def ask():
        p.get_by_label("Your name").fill("E2E New")
        p.get_by_label("User ID").fill("E2ENEW")
        p.get_by_label("Password", exact=True).fill(PASSWORD)
        p.get_by_label("Password again").fill("something else")
        p.locator("button[type=submit]").click()
        p.locator("text=The passwords are not the same").wait_for()
        p.get_by_label("Password again").fill(PASSWORD)
        p.locator("button[type=submit]").click()
        p.locator("text=An admin has to approve your account").wait_for()

    try:
        p.goto(link)
        p.locator("h2", has_text="Make your account").wait_for()
        for scheme in ("light", "dark"):
            p.emulate_media(color_scheme=scheme)
            p.wait_for_timeout(300)
            assert not (low := p.evaluate(CONTRAST)), low
            s.shot(f"signup-{scheme}")
        wide = p.evaluate("document.documentElement.scrollWidth - innerWidth")
        assert wide <= 0, f"the page is {wide} pixels wider than the phone"
        ask()
        assert PASSWORD not in p.evaluate("JSON.stringify(localStorage)")
        p.reload()  # coming back later
        p.locator("text=An admin has to approve your account").wait_for()

        admin.open("connect")
        admin.open("admin")
        waiting.locator("tr", has_text="E2ENEW").locator("text=waiting").wait_for()
        admin.shot("signup-waiting")
        waiting.locator("button", has_text="Reject").click()
        waiting.locator("text=Nobody is waiting").wait_for()
        assert "Reject E2E New (E2ENEW)?" in admin.dialogs[-1], admin.dialogs
        p.locator("h2", has_text="Not approved").wait_for()
        p.locator("button", has_text="Try again").click()
        ask()

        # Nothing here can make a real account, so the server's answers are pretended from now on
        state = {"state": "approved", "userID": "E2ENEW"}
        p.route("**/api/v2/signup/status", lambda r: r.fulfill(json=state))
        p.locator("text=Your account is being made").wait_for()
        state.update(state="failed")
        p.locator("text=Something went wrong").wait_for()
        state.update(state="done", userID=USER)
        p.locator("text=Your account is ready").wait_for()
        s.shot("signup-ready")
        p.locator("button", has_text="Sign in").click()
        p.locator(".mobile-bar").wait_for()
        assert p.evaluate("localStorage.getItem('lanista.signup')") is None
        p.goto(link)
        p.locator(f"text=You are signed in as {USER}").wait_for()
    finally:
        # Also when something failed above: no request and no link stays
        call = "async ([m, u]) => (await fetch('/api/v2' + u, {method: m, headers: {'X-API-KEY': JSON.parse(localStorage.getItem('lanista.settings')).apiKey}})).text()"
        for one in json.loads(a.evaluate(call, ["GET", "/signups"])):
            if one["userID"] == "E2ENEW" and one["state"] == "waiting":
                a.evaluate(call, ["POST", "/signups/E2ENEW/reject"])
        admin.open("connect")
        admin.open("admin")
        while row.count():
            row.first.locator("button", has_text="Delete").click()
            links.locator("[role=alert], .alert.ok").first.wait_for()
            a.wait_for_timeout(500)
    p.goto(URL + "/ui/#/")
    p.goto(link)
    p.locator("text=This link does not work").wait_for()
    s.close()
    admin.close()


def test_admin_rights(browser, key):
    """An admin makes a user an admin, takes it away again, and cannot do so for themselves."""
    s = Site(browser).sign_in_as_admin()
    p = s.page
    is_admin = lambda: next(u["isAdmin"] for u in json.loads(cli("users", "list", "all", "--json")) if u["userID"] == USER)
    s.open("admin")
    row = p.locator("tr", has=p.locator("td", has_text=re.compile(f"^{USER}$"))).first
    try:
        row.locator("text=Make admin").click()
        row.locator("text=Remove admin").wait_for()
        s.shot("admin-rights")
        assert is_admin() and "Make E2EWEB an admin?" in s.dialogs[-1]
        row.locator("text=Remove admin").click()
        row.locator("text=Make admin").wait_for()
        assert not is_admin()
    finally:
        cli("users", "demote", "-i", USER, check=False)
    me = json.loads(cli("users", "list", "--json"))[0]["userID"]
    mine = p.locator("tr", has=p.locator("td", has_text=re.compile(f"^{me}$"))).first
    assert mine.locator("text=Remove admin").count() == 0
    s.close()


def test_blueprint_files(browser, key):
    """Save a range as a blueprint, copy it, export it, and import the file under another ID."""
    s = Site(browser).sign_in()
    p = s.page
    p.locator(".sidebar").wait_for()
    s.open("blueprints")
    row = lambda name: p.locator("tr", has_text=name).first
    p.fill('[placeholder^="ID, e.g."]', "e2e-web")
    p.locator("button", has_text=re.compile("^Save .* as a blueprint")).click()
    row("e2e-web").locator("text=Details").click()
    p.fill('[aria-label="ID of the copy"]', "e2e-copy")
    p.locator("button", has_text=re.compile("^Copy$")).click()
    row("e2e-copy").wait_for()
    with p.expect_download() as d:
        p.click("text=Export as a file")
    with tempfile.TemporaryDirectory() as tmp:
        file = pathlib.Path(tmp) / d.value.suggested_filename
        d.value.save_as(file)
        p.fill('[placeholder^="ID, e.g."]', "e2e-import")
        p.set_input_files('input[aria-label="Import a file"]', file)
        row("e2e-import").wait_for()
    s.shot("blueprint-files")
    configs = {cli("blueprint", "config", "get", i, key=key) for i in ("e2e-web", "e2e-copy", "e2e-import")}
    assert len(configs) == 1, configs
    for i in "e2e-web", "e2e-copy", "e2e-import":
        cli("blueprint", "rm", i, "--no-prompt", key=key)
    s.close()


def test_default_range(browser, key):
    """Choose another range as the default."""
    cli("range", "create", "-r", "E2EWEB2", "-n", "second", "--users", USER)
    try:
        s = Site(browser).sign_in()
        p = s.page
        p.locator(".sidebar").wait_for()
        s.open("ranges")
        for name in "E2EWEB2", USER:
            row = p.locator("tr", has=p.locator("b", has_text=re.compile(f"^{name}$")))
            row.locator("text=Make default").click()
            row.locator(".badge", has_text="default").wait_for()
            assert json.loads(cli("range", "default", "get", "--json", key=key))["defaultRangeID"] == name
        s.close()
    finally:
        cli("range", "rm-range", "-r", "E2EWEB2", "--no-prompt")


def test_schedule_and_end_date(browser, key):
    """Both are set on a phone, seen by the command and by an admin, and removed again."""
    s = Site(browser, viewport={"width": 390, "height": 800}).sign_in()
    p = s.page
    p.locator(".mobile-bar").wait_for()
    s.open("range")
    card = lambda title: p.locator(".card", has=p.locator("h2", has_text=re.compile(f"^{title}$")))
    schedule, end = card("Schedule"), card("End date")
    schedule.locator("text=has no schedule").wait_for()
    schedule.locator("input[type=time]").nth(0).fill("08:00")
    schedule.locator("input[type=time]").nth(1).fill("18:00")
    for day in ("sat", "sun"):
        schedule.get_by_label(day).uncheck()
    schedule.locator("button", has_text="Save").click()
    schedule.locator("text=on at 08:00 and off at 18:00, mon-fri").wait_for()
    seen = json.loads(cli("range", "schedule", "--json", key=key))
    assert seen["days"] == ["mon", "tue", "wed", "thu", "fri"] and "T08:00:00" in seen["nextStart"], seen

    end.locator("text=has no end date").wait_for()
    end.locator("input").fill("2020-01-01T10:00")
    end.locator("button", has_text="Set end date").click()
    end.locator("text=must be in the future").wait_for()
    soon = time.strftime("%Y-%m-%dT%H:%M", time.gmtime(time.time() + 20 * 3600))
    end.locator("input").fill(soon)
    end.locator("button", has_text="Set end date").click()
    p.locator("[role=alert]", has_text="deletes ALL VMs").wait_for()
    assert "ALL VMs of range" in s.dialogs[-1], s.dialogs
    assert soon.replace("T", " ") in cli("range", "expire", key=key)
    wide = p.evaluate("document.documentElement.scrollWidth - innerWidth")
    assert wide <= 0, f"the page is {wide} pixels wider than the phone"
    for theme in ("Light", "Dark"):
        p.click("[aria-label=Menu]")
        p.click(f"[aria-label={theme}]")
        p.locator(".backdrop").click(position={"x": 380, "y": 400})
        p.wait_for_timeout(400)
        assert not (low := p.evaluate(CONTRAST)), low
        end.scroll_into_view_if_needed()
        s.shot(f"schedule-{theme.lower()}")

    admin = Site(browser).sign_in_as_admin()
    admin.open("ranges")
    admin.page.locator("tr", has_text=USER).locator("text=VMs are deleted").wait_for()
    admin.close()
    out = cli("range", "expire", "off", "-r", USER)
    assert "no end date" in out, out
    schedule.locator("button", has_text="Turn off").click()
    schedule.locator("text=has no schedule").wait_for()
    p.reload()
    end.locator("text=has no end date").wait_for()
    assert p.locator("[role=alert]").count() == 0
    # The command says it before it asks, and an answer other than y changes nothing
    asked = subprocess.run([CLI, "--url", URL, "range", "expire", "set", "--in", "5d"], input="n\n", capture_output=True, text=True,
                           env=dict(os.environ, LANISTA_API_KEY=key), timeout=60)
    assert asked.returncode and "ALL VMs of range" in asked.stdout + asked.stderr, asked
    assert json.loads(cli("range", "expire", "--json", key=key))["expiresAt"] == ""
    cli("range", "expire", "set", "--in", "5d", "--no-prompt", key=key)
    assert "End date: On " in cli("range", "status", key=key)
    cli("range", "expire", "off", key=key)
    s.close()


def test_role_settings(browser, key):
    """Choose a role for a VM in the builder and give it a setting."""
    cli("range", "config", "rm-vm", "--all", key=key)
    s = Site(browser).sign_in()
    p = s.page
    p.locator(".sidebar").wait_for()
    s.open("builder")
    p.locator(".palette .tile", has_text="Debian 12").click()
    field = lambda name: p.locator(".field", has=p.locator("span", has_text=re.compile("^" + name))).locator("select,textarea")
    field("Roles").select_option("geerlingguy.docker")
    settings = field("Role settings")
    settings.fill("docker_edition=ce")
    settings.blur()
    p.locator("text=write one").wait_for()
    settings.fill("docker_edition: ce # free\ndocker_users: [debian]")
    settings.blur()
    s.shot("role-settings")
    p.locator("button", has_text=re.compile("^Save$")).click()
    p.wait_for_timeout(2000)
    config = cli("range", "config", "get", key=key)
    assert "docker_edition: ce # free" in config and "- geerlingguy.docker" in config, config
    s.close()


def test_builder(browser, key):
    """Build a range by clicking and dragging, and check what was saved. With DEPLOY=1 also use it."""
    cli("range", "config", "rm-vm", "--all", key=key)
    s = Site(browser).sign_in()
    p = s.page
    p.locator(".sidebar").wait_for()
    s.open("builder")
    field = lambda name: p.locator(".field", has=p.locator("span", has_text=re.compile("^" + re.escape(name)))).locator("input,select")
    debian = p.locator(".palette .tile", has_text="Debian 12")
    debian.click()
    field("Name (after").fill("web01")
    field("Name (after").press("Enter")
    field("RAM").select_option("1")
    field("CPU").select_option("1")
    debian.drag_to(p.locator(".network.add"))
    field("RAM").select_option("1")
    field("CPU").select_option("1")
    field("Traffic between").select_option("REJECT")
    s.shot("builder")
    if not DEPLOY:
        p.locator("button", has_text=re.compile("^Save$")).click()
        p.wait_for_timeout(2000)
    else:
        p.click("text=Save and deploy")
        p.wait_for_url("**/#/range", timeout=60000)
    config = cli("range", "config", "get", key=key)
    assert "web01" in config and config.count("vm_name") == 2 and "inter_vlan_default: REJECT" in config, config
    s.close()


def test_builder_more_settings(browser, key):
    """The folded settings of a VM and the firewall rules. The server checks the config when it is saved."""
    cli("range", "config", "rm-vm", "--all", key=key)
    s = Site(browser).sign_in()
    p = s.page
    p.locator(".sidebar").wait_for()
    s.open("builder")
    field = lambda name: p.locator(".inspector .field", has=p.locator("span", has_text=re.compile("^" + re.escape(name)))).locator("input,select")
    rules = p.get_by_label("Firewall rules", exact=True)
    p.locator(".palette .tile", has_text="Debian 12").click()
    p.locator("summary", has_text="More settings").click()
    field("More DNS names").fill("www.example.com, *.corp.lab")
    field("More DNS names").press("Enter")
    p.locator(".more .check", has_text="snapshot").locator("input").uncheck()

    rules.locator("button", has_text="Add a rule").click()
    rules.get_by_label("From").select_option("wireguard")
    rules.get_by_label("To", exact=True).select_option(label=f"{USER}-debian-1")
    rules.get_by_label("Ports").fill("80,99999")
    rules.locator("button", has_text="Add rule").click()
    rules.locator("text=from 1 to 65535").wait_for()
    rules.get_by_label("Ports").fill("80,443")
    rules.get_by_label("Name").fill("web")
    s.shot("builder-rule")
    rules.locator("button", has_text="Add rule").click()
    rules.locator("button", has_text="Add a rule").click()
    rules.get_by_label("What to do").select_option("REJECT")
    rules.get_by_label("Protocol").select_option("icmp")
    rules.locator("button", has_text="Add rule").click()
    rules.locator("text=the lowest in the list wins").wait_for()
    p.get_by_label("Move web down").click()
    # The rule goes with the VM
    field("Address ends in").fill("77")
    field("Address ends in").press("Enter")
    rules.locator("li", has_text=".77)").wait_for()
    for scheme in ("light", "dark"):
        p.emulate_media(color_scheme=scheme)
        p.wait_for_timeout(300)
        assert not (low := p.evaluate(CONTRAST)), low
        s.shot(f"builder-more-{scheme}")
    p.locator("button", has_text=re.compile("^Save$")).click()
    p.locator("text=Nothing is deployed yet").wait_for()
    config = cli("range", "config", "get", key=key)
    for part in ("- www.example.com", "snapshot: false", "block_internet: true", "ports: 80,443", "ip_last_octet_dst: 77", "vlan_src: wireguard"):
        assert part in config, config
    assert config.index("icmp") < config.index("name: web"), config
    s.close()


def test_deploy_a_part(browser, key):
    """Tick steps on the Builder and Range pages. The deploys are only pretended."""
    cli("range", "config", "rm-vm", "--all", key=key)
    s = Site(browser).sign_in()
    p = s.page
    p.locator(".sidebar").wait_for()
    asked = []
    p.route("**/api/v2/range/deploy*", lambda r: (asked.append(r.request.post_data_json), r.fulfill(json={"result": "pretended"})))
    plan = {"problems": [], "warnings": [], "vms": [], "summary": {"create": 1}}
    p.route("**/api/v2/range/plan*", lambda r: r.fulfill(json=plan))
    tick = lambda tag: p.locator(".tags label", has=p.locator("b", has_text=re.compile(f"^{tag}$"))).locator("input").check()

    s.open("builder")
    p.locator(".palette .tile", has_text="Debian 12").click()
    p.locator("summary", has_text="Choose what to deploy").click()
    tick("network")
    assert p.locator(".tags b", has_text="generate-rdp").count() == 0
    p.locator(".tags").scroll_into_view_if_needed()
    s.shot("deploy-tags-builder")
    p.locator("button", has_text="Save and deploy only a part").click()
    p.wait_for_url("**/#/range", timeout=60000)
    assert "Only these steps run: network." in s.dialogs[-1] and "1 VM(s) of this config do not exist" in s.dialogs[-1], s.dialogs

    p.locator("summary", has_text="Choose what to deploy").click()
    tick("dns-rewrites")
    tick("vm-deploy")
    p.get_by_label("Only these VMs").fill("web*")
    for scheme in ("light", "dark"):
        p.emulate_media(color_scheme=scheme)
        p.wait_for_timeout(300)
        assert not (low := p.evaluate(CONTRAST)), low
        s.shot(f"deploy-tags-{scheme}")
    p.set_viewport_size({"width": 390, "height": 800})
    assert p.evaluate("document.documentElement.scrollWidth - innerWidth") <= 0
    with p.expect_response(lambda r: "/range/deploy" in r.url):
        p.locator("button", has_text="Deploy only a part").click()
    assert "Only on: web*" in s.dialogs[-1], s.dialogs
    p.locator("button", has_text="clear all").click()
    p.get_by_label("Only these VMs").fill("")
    with p.expect_response(lambda r: "/range/deploy" in r.url):
        p.locator("button", has_text=re.compile("^Deploy$")).click()
    assert asked == [{"tags": "network"}, {"tags": "dns-rewrites,vm-deploy", "limit": "web*"}, {}], asked
    s.close()


def test_ticked_machines(browser, key):
    """Buttons for ticked VMs, downloads, and the messages about roles. VMs and their answers are pretended."""
    s = Site(browser).sign_in_as_admin()
    p = s.page
    vm = lambda i, name, **more: {"ID": i, "proxmoxID": i, "rangeNumber": 9, "name": name, "poweredOn": True, "ip": f"10.9.10.{i}", "cpu": 2, "ram": 4, **more}
    vms = [vm(11, "X-pc01"), vm(12, "X-web01"), vm(13, "X-router", isRouter=True)]

    def get_range(r):
        answer = r.fetch()
        r.fulfill(response=answer, json={**answer.json(), "VMs": vms})

    machine = lambda i, name, os: {"name": name, "proxmoxID": i, "ip": f"10.9.10.{i}", "poweredOn": True, "os": os, "ssh": "",
                                   "logins": [{"user": "a", "password": "b"}], "rdpFile": "full address:s:x" if os == "windows" else ""}
    info = {"rangeID": "X", "network": "10.9.0.0/16", "tailnet": "", "usesKeys": False,
            "machines": [machine(11, "X-pc01", "windows"), machine(12, "X-web01", "linux"), machine(14, "X-pc02", "windows")]}
    asked = []
    p.route(re.compile(r"/api/v2/range(\?.*)?$"), get_range)
    p.route("**/api/v2/range/connect*", lambda r: r.fulfill(json=info))
    p.route("**/api/v2/range/etchosts*", lambda r: r.fulfill(body="10.9.10.11 X-pc01"))
    for path in ("range/deploy", "testing/update"):
        p.route(f"**/api/v2/{path}*", lambda r: (asked.append(r.request.post_data_json), r.fulfill(json={"result": "pretended"})))
    s.open("connect")  # the Range page is open already, without these answers
    s.open("range")
    p.get_by_label("Choose X-web01").check()
    p.locator("button", has_text="Run roles again").click()
    p.locator("button", has_text="Windows updates").click()
    p.locator("text=None of these is a Windows VM").wait_for()
    p.get_by_label("Choose X-pc01").check()
    p.locator("button", has_text="Windows updates").click()
    p.locator("text=Installing updates on X-pc01.").wait_for()
    s.shot("ticked-machines")
    p.locator("button", has_text="Deploy only a part").click()
    p.wait_for_timeout(500)
    assert "Only on: X-web01, X-pc01" in s.dialogs[-1], s.dialogs
    assert asked == [{"tags": "user-defined-roles", "limit": "X-web01"}, {"name": "X-pc01"}, {"limit": "X-web01,X-pc01"}], asked
    p.locator("text=Choose what to deploy").click()
    p.get_by_label("deploy all others").check()
    p.locator("button", has_text="Deploy only a part").click()
    p.wait_for_timeout(500)
    assert "All except: X-web01, X-pc01" in s.dialogs[-1] and asked[-1] == {"exclude": ["X-web01", "X-pc01"]}, (s.dialogs, asked)
    s.shot("all-except-ticked")

    s.open("connect")
    with p.expect_download() as d:
        p.click("text=all remote desktop files")
    with zipfile.ZipFile(d.value.path()) as z:
        assert z.namelist() == ["X-pc01.rdp", "X-pc02.rdp"] and z.testzip() is None
    with p.expect_download() as d:
        p.click("text=names of the machines for your hosts file")
    assert pathlib.Path(d.value.path()).read_text() == "10.9.10.11 X-pc01"

    p.route("**/api/v2/diagnostics", lambda r: r.fulfill(json={"cpu": {"model": "Test CPU", "cores": 4}, "storage_pools": [], "pveperf": {
        "buffered_reads": "90 MB/sec", "average_seek_time": "9 ms", "fsyncs_per_second": 41.5, "dns_ext": "20 ms"}}))
    s.open("admin")
    p.locator("button", has_text="Measure").click()
    p.locator("text=42 safe writes per second: this is slow").wait_for()

    with tempfile.NamedTemporaryFile("w", suffix=".yml") as f:
        f.write("title: E2E\nobjectives:\n  - {id: a, title: A, points: 1, answers: [x]}\n")
        f.flush()
        cli("exercise", "set", "e2e-ex", f.name)
    s.open("exercises")
    row = p.locator("tr", has_text="e2e-ex")
    row.locator("button", has_text="Delete").click()
    row.wait_for(state="detached")
    s.close()


def deployed(key):
    """Wait for the deploy to end."""
    for _ in range(240):
        r = json.loads(cli("range", "list", "--json", key=key))
        if r["rangeState"] not in ("DEPLOYING", "WAITING"):
            break
        time.sleep(15)
    assert r["rangeState"] == "SUCCESS", r["rangeState"]


# The number of different colors a canvas shows
COLORS = "c=>new Set(new Uint32Array(c.getContext('2d').getImageData(0,0,c.width,c.height).data.buffer)).size"


def test_console(browser, key):
    """The screen of a running VM shows in the browser and reacts to the keyboard. Runs after test_builder deployed."""
    if not DEPLOY:
        return "skipped: set DEPLOY=1"
    deployed(key)
    s = Site(browser).sign_in()
    s.page.locator(".sidebar").wait_for()
    s.open("range")
    s.page.click("text=Earlier deploys")
    s.page.locator("details tr", has_text="success").first.locator("text=Show log").click()
    s.page.locator("details pre", has_text="PLAY RECAP").wait_for()
    s.shot("range-deployed")
    s.page.locator("tr", has_text="web01").locator("text=console").click()
    canvas = s.page.locator(".console canvas")
    canvas.wait_for()
    s.page.wait_for_timeout(3000)
    before = canvas.evaluate("c=>c.toDataURL()")
    assert canvas.evaluate(COLORS) > 1, "the console is empty"
    canvas.click()
    s.page.keyboard.type("lanista")
    s.page.wait_for_timeout(2000)
    s.shot("console")
    assert canvas.evaluate("c=>c.toDataURL()") != before, "the console does not react to the keyboard"
    s.close()


def test_screens(browser, key):
    """Every running VM shows on one page, and a click opens its console."""
    if not DEPLOY:
        return "skipped: set DEPLOY=1"
    s = Site(browser).sign_in()
    s.page.locator(".sidebar").wait_for()
    s.open("screens")
    s.page.wait_for_function("document.querySelectorAll('.screen canvas').length >= 3")  # the router and two VMs
    s.page.wait_for_timeout(4000)
    s.shot("screens")
    for canvas in s.page.locator(".screen canvas").all():
        assert canvas.evaluate(COLORS) > 1, "a screen is empty"
    s.page.locator(".screen", has_text="web01").locator("a").click()
    s.page.locator("text=(Connected)").wait_for()
    s.close()


def test_ssh(browser, key):
    """A shell in the browser: it takes commands, knows its size, and says when a password is wrong."""
    if not DEPLOY:
        return "skipped: set DEPLOY=1"
    s = Site(browser).sign_in()
    p = s.page
    p.locator(".sidebar").wait_for()
    s.open("connect")
    p.locator("tr", has_text="web01").locator("a[href^='#/remote/']").click()
    p.locator("text=(Connected)").wait_for()
    p.wait_for_timeout(2000)
    p.keyboard.type("echo sum-$((40+2)); stty size\n")
    p.wait_for_function("document.querySelector('.xterm-rows').innerText.includes('sum-42')")
    p.wait_for_timeout(1000)
    s.shot("ssh")
    text = p.locator(".xterm-rows").inner_text()
    size = re.search(r"(?m)^(\d+) (\d+)\s*$", text)
    assert size and int(size[2]) > 90, "the shell does not know the size of the terminal:\n" + text
    p.locator("select").last.select_option("")
    p.get_by_label("User", exact=True).fill("debian")
    p.get_by_label("Password", exact=True).fill("wrong")
    p.locator("button", has_text="Reconnect").click()
    p.locator("text=unable to authenticate").wait_for()
    s.close()


def guacamole_tab(s, machine, link):
    """Click a link on the Connect page and wait for the session in the new tab."""
    s.open("connect")
    with s.page.context.expect_page() as opened:
        s.page.locator("tr", has_text=machine).get_by_role("button", name=link).click()
    tab = opened.value
    tab.set_default_timeout(60000)
    tab.locator(".client-main .display canvas").first.wait_for(state="attached")
    tab.wait_for_function(f"[...document.querySelectorAll('.display canvas')].some(c=>c.width>300&&({COLORS})(c)>1)")
    assert "ticket" not in tab.url, "the ticket stays in the address"
    return tab


PICTURE = "[...document.querySelectorAll('.display canvas')].map(c=>c.width&&c.height?c.toDataURL():'').join()"


def reacts(tab, act):
    tab.wait_for_timeout(3000)
    before = tab.evaluate(PICTURE)
    act()
    tab.wait_for_timeout(4000)
    return tab.evaluate(PICTURE) != before


def test_guacamole(browser, key):
    """Guacamole: SSH in a new tab, only the own machines, and a colleague who joins with a link."""
    if not DEPLOY:
        return "skipped: set DEPLOY=1"
    cli("guacamole", "deploy")
    cli("guacamole", "settings", "--sharing", "on")
    s = Site(browser).sign_in()
    s.page.locator(".sidebar").wait_for()
    tab = guacamole_tab(s, "web01", "SSH here")
    assert reacts(tab, lambda: tab.keyboard.type("echo sum-$((40+2))\n")), "the shell does not react"
    tab.screenshot(path=OUT / "guacamole-ssh.png")

    tab.keyboard.press("Control+Alt+Shift")
    tab.locator("#guac-menu .share-menu").click()
    tab.locator("#guac-menu a, #guac-menu li", has_text="Work together").last.click()
    link = tab.locator("#guac-menu a[href*='key=']").first.get_attribute("href")
    tab.screenshot(path=OUT / "guacamole-share.png")
    cli("users", "add", "-i", USER + "2", "-n", "Test Guest", "-e", "e2eweb2@example.com", "-p", PASSWORD)
    try:
        guest = Site(browser)
        p = guest.page
        p.goto(link)
        p.locator("input[type=password]").wait_for()
        p.locator("input").nth(0).fill(USER + "2")
        p.locator("input[type=password]").fill(PASSWORD)
        p.locator("button[type=submit]").first.click()
        p.wait_for_function(f"[...document.querySelectorAll('.display canvas')].some(c=>c.width>300&&({COLORS})(c)>1)", timeout=60000)
        assert "/client/" in p.url, "the shared session does not open by itself: " + p.url
        cli("guacamole", "sync")
        assert reacts(p, lambda: p.keyboard.type("echo guest\n")), "the guest cannot type"
        p.screenshot(path=OUT / "guacamole-guest.png")
        tree = guest.page.request.get(URL + "/guacamole/api/session/data/postgresql/connectionGroups/ROOT/tree",
                                      headers={"Guacamole-Token": p.evaluate("JSON.parse(localStorage.GUAC_AUTH_TOKEN)")}).text()
        assert "web01" not in tree, "the guest sees the range"
    finally:
        cli("users", "rm", "-i", USER + "2", "--delete-range", "--no-prompt", check=False)

    s.open("connect")
    with s.page.context.expect_page() as opened:
        s.page.get_by_role("button", name="Open Guacamole").click()
    home = opened.value
    home.locator("text=web01").first.wait_for()
    home.screenshot(path=OUT / "guacamole-home.png")
    s.page.context.close()


def test_remote_desktop(browser, key):
    """The desktop of a Windows VM in the browser: it shows, it reacts, and a wrong password is explained."""
    if not WINDOWS:
        return "skipped: set DEPLOY=windows"
    config = OUT / "windows.yml"
    config.write_text("""lanista:
  - vm_name: "{{ range_id }}-ws01"
    hostname: ws01
    template: win11-25h2-x64-pro-template
    vlan: 10
    ip_last_octet: 21
    ram_gb: 4
    cpus: 2
    windows:
      install_additional_tools: false
""")
    cli("range", "config", "rm-vm", "--all", key=key)
    cli("range", "config", "set", "-f", str(config), key=key)
    cli("range", "deploy", key=key)
    time.sleep(10)
    deployed(key)
    s = Site(browser).sign_in()
    p = s.page
    p.locator(".sidebar").wait_for()
    s.open("connect")
    p.locator("tr", has_text="ws01").locator("a[href^='#/remote/']").click()
    p.locator("text=(Connected)").wait_for(timeout=60000)
    canvas = p.locator("iron-remote-desktop canvas")
    p.wait_for_timeout(15000)
    assert canvas.evaluate(COLORS) > 50, "the desktop is empty"
    before = canvas.evaluate("c=>c.toDataURL()")
    p.locator("button", has_text="Windows key").click()
    p.wait_for_timeout(4000)
    s.shot("remote-desktop")
    box = canvas.bounding_box()
    assert box["y"] + box["height"] <= 900, "the taskbar is below the edge of the window"
    assert canvas.evaluate("c=>c.toDataURL()") != before, "the desktop does not react"
    p.locator("select").last.select_option("")
    p.get_by_label("User", exact=True).fill("localuser")
    p.get_by_label("Password", exact=True).fill("wrong")
    p.locator("button", has_text="Reconnect").click()
    p.locator("text=did not accept this user").wait_for(timeout=60000)
    s.close()


# The part of the picture that changed since the last call
CHANGED = """()=>{const c=[...document.querySelectorAll('.display canvas')].find(c=>c.width>300);
const d=c.getContext('2d').getImageData(0,0,c.width,c.height).data,o=window.before;window.before=d;
if(!o||o.length!=d.length)return 1;let n=0;for(let i=0;i<d.length;i++)if(d[i]!=o[i]){n++;i|=3}return n*4/d.length}"""


def test_guacamole_desktop(browser, key):
    """The Windows VM of test_remote_desktop in Guacamole."""
    if not WINDOWS:
        return "skipped: set DEPLOY=windows"
    s = Site(browser).sign_in()
    s.page.locator(".sidebar").wait_for()
    tab = guacamole_tab(s, "ws01", "remote desktop here")
    tab.wait_for_function(f"[...document.querySelectorAll('.display canvas')].some(c=>c.width>300&&({COLORS})(c)>50)")
    tab.wait_for_timeout(15000)
    tab.evaluate(CHANGED)
    tab.wait_for_timeout(3000)
    tab.evaluate(CHANGED)
    tab.keyboard.press("Control+Escape")
    tab.wait_for_timeout(3000)
    assert tab.evaluate(CHANGED) > 0.1, "the Start menu does not open"
    tab.screenshot(path=OUT / "guacamole-desktop.png")
    s.page.context.close()


def main():
    if unknown := [name for name in sys.argv[1:] if not callable(globals().get(name)) or not name.startswith("test_")]:
        sys.exit(f"there is no test {', '.join(unknown)}")
    if not URL or not os.environ.get("LANISTA_API_KEY"):
        sys.exit("set LANISTA_URL and LANISTA_API_KEY (see test/README.md)")
    OUT.mkdir(parents=True, exist_ok=True)
    cli("users", "rm", "-i", USER, "--delete-range", "--no-prompt", check=False)
    key = json.loads(cli("users", "add", "-i", USER, "-n", "Test Web", "-e", EMAIL, "-p", PASSWORD, "--json"))["apiKey"]
    failed = 0
    try:
        with sync_playwright() as pw:
            browser = pw.chromium.launch()
            for name, test in list(globals().items()):
                if not name.startswith("test_") or (sys.argv[1:] and name not in sys.argv[1:]):
                    continue
                try:
                    print("ok  ", name, test(browser, key) or "")
                except Exception:
                    failed += 1
                    for i, c in enumerate(browser.contexts):
                        c.pages[0].screenshot(path=OUT / f"FAILED-{name}-{i}.png")
                        c.close()
                    print("FAIL", name)
                    traceback.print_exc()
    finally:
        if os.environ.get("LANISTA_KEEP") != "1":
            cli("users", "rm", "-i", USER, "--delete-range", "--no-prompt", check=False)
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
