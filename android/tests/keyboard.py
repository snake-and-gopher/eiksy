"""Exercise the installed APK on an isolated emulator and a loopback SSH stub."""
import os
import re
import socket
import subprocess
import threading
import time
import xml.etree.ElementTree as ET
import paramiko


class Fixture(paramiko.ServerInterface):
    def get_allowed_auths(self, username):
        return "password"

    def check_auth_password(self, username, password):
        if username != "tester" or password != "testOnly42":
            return paramiko.AUTH_FAILED
        return paramiko.AUTH_SUCCESSFUL

    def check_channel_request(self, kind, chanid):
        return paramiko.OPEN_SUCCEEDED

    def check_channel_pty_request(self, *args):
        return True

    def check_channel_exec_request(self, channel, command):
        if command != b"uptime":
            return False
        def answer():
            time.sleep(.2)
            channel.sendall(b"fixture uptime OK")
            channel.send_stderr(b" stderr OK")
            channel.send_exit_status(0)
            channel.close()
        threading.Thread(target=answer, daemon=True).start()
        return True

    def check_channel_shell_request(self, channel):
        return True

    def check_channel_window_change_request(self, channel, width, height, *args):
        sizes.append((width, height))
        return True


def serve():
    with socket.create_server(("127.0.0.1", 2222)) as server:
        key = paramiko.RSAKey.generate(2048)
        client, _ = server.accept()
        with paramiko.Transport(client) as probe:
            probe.add_server_key(key)
            probe.start_server(server=Fixture())
            assert probe.accept(30) is None and not probe.is_active(), "Check opened a channel or stayed connected"
        def handle(client):
            with paramiko.Transport(client) as transport:
                transport.add_server_key(key)
                transport.start_server(server=Fixture())
                channel = transport.accept(30)
                if not ready.wait(30):
                    return
                channel.sendall(b"line\r\n" * 80 + b"test $ first check\r\nalpha result\r\ntest $ second check\r\nbeta result\r\ngamma result\r\ntest $ ")
                recent = b""
                while data := channel.recv(256):
                    recent = (recent + data)[-512:]
                    if b"beta result" in recent:
                        paste_received.set()
                    if b"\t" in data:
                        tab_received.set()
                    channel.sendall(b"\r\ntest $ ")
        while True:
            client, _ = server.accept()
            threading.Thread(target=handle,args=(client,),daemon=True).start()


def shell(*args):
    return subprocess.check_output(["adb", "shell", *map(str, args)], text=True, timeout=15)


def screen():
    for attempt in range(3):
        try:
            shell("uiautomator", "dump", "/sdcard/ui.xml")
            break
        except subprocess.CalledProcessError as error:
            if error.returncode != 137 or attempt == 2:
                raise
            time.sleep(2)
    return list(ET.fromstring(shell("cat", "/sdcard/ui.xml")).iter("node"))


def bounds(node):
    return list(map(int, re.findall(r'\d+', node.get("bounds"))))


def tap(node):
    x, y, right, bottom = bounds(node)
    shell("input", "tap", (x+right)//2, (y+bottom)//2)
    time.sleep(.6)


def find(label):
    for _ in range(3):
        nodes = screen()
        for node in nodes:
            if label.lower() in node.get("text","").lower():
                return node
    raise AssertionError("Missing "+label+" in "+str([n.get("text") for n in nodes][:28]))


def check_logo(label):
    for _ in range(3):
        nodes = screen()
        for n in nodes:
            if label in (n.get("text"), n.get("content-desc")):
                x, y, right, bottom = bounds(n)
                assert right > x and bottom > y
                return
    raise AssertionError("Missing image: " + label + " " + str([(n.get("text"), n.get("content-desc")) for n in nodes][:18]))


tab_received = threading.Event()
paste_received = threading.Event()
sizes = []
ready = threading.Event()
threading.Thread(target=serve, daemon=True).start()
subprocess.run(["adb","reverse","tcp:2222","tcp:2222"],check=True)
shell("settings","put","secure","show_ime_with_hard_keyboard",0)
check_logo("Eiksy logo")
tap(find("New session"))
fields = [n for n in screen() if n.get("class")=="android.widget.EditText"]
assert len(fields)>=5, "Login form unavailable"
for field, text in zip(fields[1:5], ["127.0.0.1","22","tester","testOnly42"]):
    tap(field)
    shell("input","text",text)
    time.sleep(.6)
    if "mInputShown=true" in shell("dumpsys","input_method"):
        shell("input","keyevent","BACK")
        time.sleep(.6)
shell("input","swipe",550,1500,550,700,250)
time.sleep(1)
tap(find("Check Connection"))
tap(find("Trust host"))
find("Connection successful")
tap(next(n for n in screen() if n.get("class")=="android.widget.CheckBox"))
tap(find("Save Session"))
find("tester@127.0.0.1:2222")
find("Offline")
package = "com.snakeandgopher.eiksy.preview"
shell("am","force-stop",package)
if os.environ.get("UPDATE_APK"):
    subprocess.run(["adb","install","-r",os.environ["UPDATE_APK"]],check=True,timeout=60)
shell("am","start","-W","-n",package+"/.MainActivity")
if os.environ.get("EIKSY_VERSION"):
    find(os.environ["EIKSY_VERSION"])
find("tester@127.0.0.1:2222")
find("Offline")
tap(next(n for n in screen() if n.get("text","").lower()=="connect"))
shell("settings","put","secure","show_ime_with_hard_keyboard",1)
time.sleep(1)
before = bounds(find("Ctrl"))[3]
x1, y1, x2, y2 = bounds(find("Tab"))
ready.set()
time.sleep(1)
sizes.clear()
shell("input","tap",350,before//2)
time.sleep(4)
after = bounds(find("Ctrl"))[3]
print("Keyboard toolbar bottom",before,after,"PTY sizes",sizes)
ime = [line.strip() for line in shell("dumpsys","input_method").splitlines() if "mInputShown" in line or "mShowRequested" in line]
# WebView accessibility can cache old bounds. Tap Tab just above the
# actual keyboard window and verify the byte received at the remote PTY.
windows = shell("dumpsys", "window", "displays")
sources = [l.strip() for l in windows.splitlines() if re.search(r"type=ime\b",l,re.I)]
frames = re.findall(r"frame=\[0,(\d+)\].*?visible=true", "\n".join(sources), re.I)
assert frames, str(sources[:2] or [l.strip() for l in windows.splitlines() if 'ime' in l.lower()][:5])
top = int(frames[0])
assert 0 < top < before-100 and sizes, f"Keyboard or PTY did not resize: {before}, {top}, {sizes}, {ime}"
shell("input","tap",(x1+x2)//2,top-(y2-y1)//2)
assert tab_received.wait(5), f"Tab not received above IME: {top}, {before}, {after}, {sizes}, {x1}, {x2}"

shell("input","keyevent","BACK")
time.sleep(1)
tap(find("Select"))
find("beta result")
tap(find("Select all"))
tap(find("Copy"))
find("Copied to clipboard")
tap(find("Done"))
find("Ctrl")
tap(next(n for n in screen() if n.get("text","")=="AI"))
tap(find("Attach terminal text"))
tap(find("second check"))
tap(find("Choose lines"))
tap(find("gamma result"))
tap(find("Attach lines"))
single=find("gamma result")
assert "second check" in single.get("text","") and "beta result" not in single.get("text","")
tap(find("Remove"))
tap(find("Attach terminal text"))
tap(find("first check"))
tap(find("second check"))
tap(find("Attach selected"))
multi=find("alpha result").get("text","")
assert "beta result" in multi and multi.index("first check") < multi.index("second check")
tap(find("Remove"))
tap(next(n for n in screen() if n.get("class")=="android.widget.EditText"))
shell("input","text","uptime")
time.sleep(1)
if "mInputShown=true" in shell("dumpsys","input_method"):
    shell("input","keyevent","BACK")
    time.sleep(1)
tap(find("Send"))
tap(find("Run once"))
find("fixture uptime OK")
find("stderr OK")

tap(next(n for n in screen() if n.get("text")=="Terminal"))
tap(find("Paste"))
find("Review paste")
assert not paste_received.is_set()
tap(find("Paste text"))
assert paste_received.wait(5), "Clipboard text did not reach the remote PTY"
tap(next(n for n in screen() if n.get("text")=="AI"))

# Verify the service survives backgrounding and a second profile has its own shell.
shell("input","keyevent","HOME")
time.sleep(2)
assert "isForeground=true" in shell("dumpsys","activity","services",package)
shell("am","start","-W","-n",package+"/.MainActivity")
find("fixture uptime OK")
tap(find("‹ Sessions"))
tap(find("Settings"))
tap(find("About"))
find("About Eiksy")
if os.environ.get("EIKSY_VERSION"):
    find(os.environ["EIKSY_VERSION"])
check_logo("Eiksy · Think. Connect. Operate.")
find("View on GitHub")
tap(find("Close"))
find("Terminal & SSH")
shell("input","swipe",550,1650,550,480,400)
time.sleep(1)
tap(find("Enable session notifications"))
tap(next(n for n in screen() if n.get("resource-id","").endswith(":id/permission_allow_button") or n.get("text","").lower()=="allow"))
assert find("Session notifications enabled").get("enabled")=="false"
tap(next(n for n in screen() if n.get("text")=="Sessions" and n.get("clickable")=="true"))
shell("settings","put","secure","show_ime_with_hard_keyboard",0)
tap(find("New session"))
fields = [n for n in screen() if n.get("class")=="android.widget.EditText"]
for field, text in zip(fields, ["Second","127.0.0.1","22","tester","testOnly42"]):
    tap(field)
    shell("input","text",text)
    time.sleep(.6)
    if "mInputShown=true" in shell("dumpsys","input_method"):
        shell("input","keyevent","BACK")
        time.sleep(.6)
shell("input","swipe",550,1500,550,700,250)
time.sleep(1)
tap(next(n for n in screen() if n.get("class")=="android.widget.CheckBox"))
tap(find("Save Session"))
tap(next(n for n in screen() if n.get("text","").lower()=="connect"))
find("Ctrl")
find("● Second")
tap(find("● 127.0.0.1"))
find("fixture uptime OK")
tap(find("Close"))
find("Resume")
find("Online")
tap(find("Connect"))
find("Ctrl")
tap(next(n for n in screen() if n.get("text","")=="AI"))
find("fixture uptime OK")
