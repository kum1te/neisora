"""Test update downloads against loopback HTTPS with an ephemeral signing key."""
import base64
import hashlib
import http.server
import json
import os
from pathlib import Path
import ssl
import subprocess
import tempfile
import threading
import time

with tempfile.TemporaryDirectory(prefix="neisora-update-https-") as tmp:
    root=Path(tmp)
    root.chmod(0o700)
    def run(*args):
        return subprocess.check_output(args,stderr=subprocess.DEVNULL)
    run("openssl","req","-x509","-newkey","rsa:2048","-nodes","-keyout",str(root/"key.pem"),
        "-out",str(root/"cert.pem"),"-subj","/CN=github.com","-addext","subjectAltName=DNS:github.com",
        "-addext","basicConstraints=critical,CA:FALSE","-days","1")
    run("openssl","genpkey","-algorithm","ED25519","-out",str(root/"sign.pem"))
    public=run("openssl","pkey","-in",str(root/"sign.pem"),"-pubout","-outform","DER")
    (root/"public.bin").write_bytes(public[-32:])
    package=b"synthetic update data\n"*4096
    (root/"package.bin").write_bytes(package)
    payload=json.dumps(dict(schema=1,version="2.1.0",files=[dict(
        name="neisora-2.1.0-linux-x64-portable.tar.gz",size=len(package),sha256=hashlib.sha256(package).hexdigest())])).encode()
    (root/"payload").write_bytes(payload)
    run("openssl","pkeyutl","-sign","-rawin","-inkey",str(root/"sign.pem"),"-in",str(root/"payload"),"-out",str(root/"signature"))
    envelope=dict(payload=base64.b64encode(payload).decode(),signature=base64.b64encode((root/"signature").read_bytes()).decode())
    requests=[]
    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self,*_):pass
        def do_GET(self):
            assert not self.headers.get("Cookie") and not self.headers.get("Authorization")
            scenario=self.headers["X-Fixture"]
            requests.append((scenario,self.path))
            if self.path.endswith("update-manifest.json"):
                document=dict(envelope)
                if scenario=="signature":document["signature"]=base64.b64encode(b"\0"*64).decode()
                data=json.dumps(document).encode()
            else:
                assert self.path.endswith("neisora-2.1.0-linux-x64-portable.tar.gz")
                if scenario=="redirect":
                    self.send_response(302)
                    self.send_header("Location","https://unrelated.invalid/package")
                    self.end_headers()
                    return
                data=package
                if scenario=="tamper":data=b"x"+data[1:]
                if scenario=="oversize":data+=b"x"
            self.send_response(200)
            self.send_header("Content-Length",str(len(data)))
            self.end_headers()
            if scenario=="slow" and not self.path.endswith("update-manifest.json"):time.sleep(.4)
            try:self.wfile.write(data)
            except (BrokenPipeError,ssl.SSLEOFError,ConnectionResetError):pass
    server=http.server.ThreadingHTTPServer(("127.0.0.1",0),Handler)
    context=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(root/"cert.pem",root/"key.pem")
    server.socket=context.wrap_socket(server.socket,server_side=True)
    thread=threading.Thread(target=server.serve_forever,daemon=True)
    thread.start()
    env=dict(os.environ,NEISORA_UPDATE_HTTPS_DIR=str(root),NEISORA_UPDATE_HTTPS_PORT=str(server.server_port))
    try:
        subprocess.run(["cargo","test","--locked","--manifest-path","src-tauri/Cargo.toml",
                        "-p","neisora-core","updates::download::tests::https_contract","--","--ignored","--nocapture"],
                        env=env,check=True,timeout=180)
        assert not any(s=="signature" and not p.endswith("update-manifest.json") for s,p in requests)
        print("Cookie-free signed HTTPS download, tampering, redirect refusal and cancellation PASS")
    finally:
        server.shutdown()
        thread.join(timeout=3)
