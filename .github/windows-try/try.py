"""Installs a signed Gradespace installer on a throwaway Windows machine and uses the app as a person would.
try.py <write|sheets|slides|pdf> <folder with the .msi> <folder for pictures and the report>"""
import ctypes, glob, json, os, re, secrets, socket, subprocess, sys, time, winreg, zipfile
app, msi_dir, out = sys.argv[1], sys.argv[2], sys.argv[3]
os.makedirs(out, exist_ok=True)
A = {"write": ("wordcraft", "Gradespace Write", "docx"), "sheets": ("gridcraft", "Gradespace Sheets", "csv"),
     "slides": ("deckcraft", "Gradespace Slides", "pptx"), "pdf": ("pdfcraft", "Gradespace PDF", "pdf")}[app]
exe_name, name, ext = A
docs = os.path.join(os.path.expanduser("~"), "Documents", "Gradespace test files"); os.makedirs(docs, exist_ok=True)
failed = []
def check(what, ok, detail=""):
    print(("PASS " if ok else "FAIL ") + what + (f"  [{str(detail)[:300]}]" if detail != "" else ""), flush=True)
    if not ok: failed.append(what)
    return ok
def ps(cmd):
    r = subprocess.run(["pwsh", "-NoProfile", "-Command", cmd], capture_output=True, text=True); return (r.stdout + r.stderr).strip()
def entries():
    found = []
    for hive in (winreg.HKEY_CURRENT_USER, winreg.HKEY_LOCAL_MACHINE):
        for view in (winreg.KEY_WOW64_64KEY, winreg.KEY_WOW64_32KEY):
            try: k = winreg.OpenKey(hive, r"Software\Microsoft\Windows\CurrentVersion\Uninstall", 0, winreg.KEY_READ | view)
            except OSError: continue
            for i in range(winreg.QueryInfoKey(k)[0]):
                try:
                    with winreg.OpenKey(k, winreg.EnumKey(k, i)) as s:
                        g = lambda n: next(iter([winreg.QueryValueEx(s, n)[0]]), "")
                        if g("DisplayName").startswith(name): found.append((g("DisplayName"), g("DisplayVersion"), g("Publisher")))
                except OSError: pass
    return sorted(set(found))
def shortcuts():
    roots = [os.path.join(os.environ[v], r"Microsoft\Windows\Start Menu") for v in ("APPDATA", "ProgramData")]
    return [p for r in roots for p in glob.glob(r + r"\**\*.lnk", recursive=True) if name in p]
def programs():
    roots = [os.path.join(os.environ["LOCALAPPDATA"], "Programs", "Gradespace"), os.path.join(os.environ["ProgramFiles"], "Gradespace")]
    return [p for r in roots for p in glob.glob(r + rf"\**\{exe_name}.exe", recursive=True)]

msi = glob.glob(msi_dir + r"\**\*.msi", recursive=True)[0]
sig = ps(f"$s=Get-AuthenticodeSignature '{msi}'; \"$($s.Status)|$($s.SignerCertificate.Subject)|$($null -ne $s.TimeStamperCertificate)\"")
check("the installer is signed by Gradespace and timestamped", sig.startswith("Valid|CN=GRADESPACE LTD") and sig.endswith("True"), sig)
def msiexec(*a):
    log = os.path.join(out, f"msi-{a[0].strip('/')}.log")
    return subprocess.run(["msiexec", *a, "/qn", "/norestart", "/l*", log]).returncode
t = time.time(); code = msiexec("/i", msi); check("it installs", code == 0, f"code {code}, {time.time()-t:.0f} s")
check("it is in Installed apps with our name and version", len(entries()) == 1 and "gradespace" in entries()[0][2].lower(), entries())
check("it has a Start menu shortcut", bool(shortcuts()), [os.path.basename(s) for s in shortcuts()])
exes = programs(); 
if not check("the program is in place", len(exes) == 1, exes): sys.exit(1)
exe = exes[0]; size = sum(os.path.getsize(os.path.join(d, f)) for d, _, fs in os.walk(os.path.dirname(exe)) for f in fs)
print(f"INFO installed size {size/1e6:.0f} MB")
types = {"write": ".docx", "sheets": ".xlsx", "slides": ".pptx", "pdf": ".pdf"}[app]
check(f"Windows offers it for {types} files", "Gradespace" in ps(f"(Get-ItemProperty 'Registry::HKEY_CLASSES_ROOT\\{types}\\OpenWithProgids' | Out-String)"))

PORT = 47391; token = secrets.token_hex(32); tok = os.path.join(out, "..", "t.tok"); open(tok, "w").write(token)
U = exe_name.upper()
class App:
    def __init__(self, *files):
        env = dict(os.environ, **{U + "_CONTROL_PORT": str(PORT), U + "_CONTROL_TOKEN": token}); t = time.time()
        self.p = subprocess.Popen([exe, *files], env=env, stderr=open(os.path.join(out, "stderr.txt"), "ab"))
        self.k = None
        while time.time() - t < 90 and self.p.poll() is None:
            try: self.k = socket.create_connection(("127.0.0.1", PORT), timeout=60); break
            except OSError: time.sleep(0.3)
        if not self.k: raise SystemExit(f"FAIL the app did not start (exit {self.p.poll()})")
        self.f = self.k.makefile("rb"); self.ready = time.time() - t; self.call("auth", {"token": token}); time.sleep(3)
    def call(self, m, p=None):
        self.k.sendall((json.dumps({"id": 1, "token": token, "method": m, "params": p or {}}) + "\n").encode())
        try: return json.loads(self.f.readline() or b'{"error":"closed"}')
        except OSError as e: return {"error": str(e)}
    def run(self, c, p=None): return self.call("engine.execute", {"command": c, "params": p or {}})
    def shot(self, n):
        if app == "pdf": desktop(n); return os.path.exists(os.path.join(out, n + ".png"))
        r = self.call("ui.screenshot", {"path": os.path.join(out, n + ".png")}); time.sleep(1); return os.path.exists(os.path.join(out, n + ".png")) or r
    def quit(self):
        self.call("ui.quit" if app == "pdf" else "app.quit")
        try: return self.p.wait(20)
        except subprocess.TimeoutExpired: self.p.kill(); return "still running after 20 s"
good = lambda r: not r.get("error") and r.get("ok", True) is not False
def desktop(n):
    ps("Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $b=[Windows.Forms.Screen]::PrimaryScreen.Bounds; $m=New-Object Drawing.Bitmap $b.Width,$b.Height; "
       f"[Drawing.Graphics]::FromImage($m).CopyFromScreen(0,0,0,0,$m.Size); $m.Save('{os.path.join(out, n + '.png')}')")

path = os.path.join(docs, "Made here." + ext)
WAGES = "Name,Sort code,Account,Start date,Net pay\r\nA Example,00-11-22,00012345,03/04/2026,980.00\r\nB Example,04-00-04,01234567,12/11/2026,1250.50\r\n"
def tiny_pdf():
    b = b"%PDF-1.4\n"; off = []
    text = b"BT /F1 24 Tf 72 700 Td (A Gradespace test page) Tj ET"
    for i, o in enumerate([b"<</Type/Catalog/Pages 2 0 R>>", b"<</Type/Pages/Kids[3 0 R]/Count 1>>", b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>",
                           b"<</Length %d>>stream\n%s\nendstream" % (len(text), text), b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>"], 1):
        off.append(len(b)); b += b"%d 0 obj%s\nendobj\n" % (i, o)
    x = len(b); b += b"xref\n0 6\n0000000000 65535 f \n" + b"".join(b"%010d 00000 n \n" % o for o in off) + b"trailer<</Size 6/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n" % x
    return b
if app == "sheets": open(path, "w", newline="").write(WAGES)
if app == "pdf": open(path, "wb").write(tiny_pdf())

a = App(); print(f"INFO ready in {a.ready:.1f} s"); check("it opens", True); got = a.shot("1-start"); check("its window draws", got is True, "" if got is True else got)
if app == "write":
    r = a.run("file.new"); r = a.run("text.insert", {"text": "Dear team,\nThis letter was written on Windows. Café, naïve, £250."}); check("typing works", good(r), r)
    r = a.run("file.save", {"path": path}); check("it saves", good(r) and os.path.exists(path), r)
elif app == "sheets":
    r = a.call("app.open", {"path": path}); check("it opens a CSV and reads UK dates", good(r), r)
    r = a.run("cell.set", {"cell": "E3", "input": "1300.00"}); check("a cell changes", good(r), r)
    r = a.call("app.save"); check("it saves", good(r), r)
elif app == "slides":
    r = a.run("file.new"); check("a new presentation starts", good(r), r)
    r = a.run("shape.insert", {"preset": "roundRect", "rect": [100, 100, 400, 120], "text": "Made on Windows, £250"}); check("a shape goes in", good(r), r)
    r = a.run("file.saveAs", {"path": path}); check("it saves", good(r) and os.path.exists(path), r)
else:
    r = a.call("ui.open", {"path": path}); time.sleep(2); check("it opens a PDF", good(r), r)
    r = a.call("ui.command", {"id": "page.rotate"}); check("a page turns", good(r), r); time.sleep(1)
    r = a.call("ui.command", {"id": "file.save"}); check("it saves", good(r), r); time.sleep(3)
a.shot("2-after-saving"); desktop("2-desktop")
mem = ps(f"[math]::Round((Get-Process -Id {a.p.pid}).WorkingSet64/1MB)"); print(f"INFO memory in use {mem} MB")
code = a.quit(); check("it closes without a question after saving", code == 0, code)
body = ""
if app in ("write", "slides"):
    if not os.path.exists(path): print("RESULT stopped: nothing was saved"); sys.exit(1)
    with zipfile.ZipFile(path) as z: body = "".join(z.read(n).decode("utf8", "ignore") for n in z.namelist() if re.search(r"(document|slides/slide\d+)\.xml$", n))
    check("the saved file holds the words", "£250" in re.sub("<[^>]+>", "", body))
elif app == "sheets":
    text = open(path, encoding="utf-8-sig", newline="").read()
    check("the CSV keeps codes, dates and pence", text.replace("\r\n", "\n").strip() == WAGES.replace("1250.50", "1300.00").replace("\r\n", "\n").strip(), repr(text))
else: check("the saved PDF has the turned page", b"/Rotate 90" in open(path, "rb").read())

a = App(path); r = a.shot("3-opened-again"); check("the file opens again from Windows", r is True and a.p.poll() is None, r if r is not True else "")
a.p.kill(); a.p.wait(); a = App(); a.shot("4-after-a-crash"); check("it starts after being ended suddenly", a.p.poll() is None); code = a.quit(); check("it closes", code == 0, code)
check("the crash record can be read", ps("(Get-WinEvent -LogName Application -MaxEvents 1).Count") == "1")
crashes = ps(f"Get-WinEvent -FilterHashtable @{{LogName='Application';ProviderName='Application Error','Windows Error Reporting';StartTime=(Get-Date).AddHours(-1)}} -ErrorAction SilentlyContinue | Where-Object Message -match '{exe_name}' | ForEach-Object {{ $_.Message.Split([char]10)[0] }}")
check("Windows recorded no crash", not crashes, crashes)
code = msiexec("/i", msi, "REINSTALL=ALL", "REINSTALLMODE=vomus"); check("installing over the top works", code == 0, code)
code = msiexec("/x", msi); check("it uninstalls", code == 0, code)
check("nothing of the program is left", not programs() and not entries() and not shortcuts(), (programs(), entries(), shortcuts()))
check("your file is still there", os.path.exists(path))
print("RESULT " + ("all passed" if not failed else f"{len(failed)} failed: " + "; ".join(failed)))
sys.exit(bool(failed))
