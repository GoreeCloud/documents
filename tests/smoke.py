#!/usr/bin/env python3
"""Synthetic local acceptance; no personal files or persistent server."""
import json, os, pathlib, secrets, subprocess, tempfile, urllib.request, urllib.error, time, hashlib, socket
repo=pathlib.Path(__file__).resolve().parent.parent
with tempfile.TemporaryDirectory() as tmp:
    root=pathlib.Path(tmp)/"library"; fixture=pathlib.Path(tmp)/"fixture.txt"; data=b"Synthetic Documents acceptance record\n"; fixture.write_bytes(data)
    token=secrets.token_hex(32)
    env=dict(os.environ,DOCUMENTS_DATA=str(root),DOCUMENTS_TOKEN=token,DOCUMENTS_WEB=str(repo/"apps/web/dist"),DOCUMENTS_PORT="0")
    server=subprocess.Popen([repo/"target/debug/goreecloud-documents"],env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
    try:
        line=server.stdout.readline(); assert "127.0.0.1:" in line,line
        url="http://"+line.strip().split()[-1]
        def request(path, method="GET", body=None, auth=True, title=None):
            headers={"Authorization":"Bearer "+token} if auth else {}
            if title:headers["X-Document-Title"]=title
            try:
                with urllib.request.urlopen(urllib.request.Request(url+path,data=body,headers=headers,method=method),timeout=5) as r:return r.status,r.read(),dict(r.headers)
            except urllib.error.HTTPError as e:return e.code,e.read(),dict(e.headers)
        assert request("/")[0]==200 and b"Documents" in request("/")[1]
        assert request("/api/v1/documents",auth=False)[0]==401
        assert request("/api/v1/documents/import","POST",data,False,"fixture.txt")[0]==401
        status,body,_=request("/api/v1/documents/import","POST",data,True,"fixture.txt");assert status==201
        doc=json.loads(body); assert doc["id"]==hashlib.sha256(data).hexdigest()
        assert request("/api/v1/documents/import","POST",data,True,"fixture.txt")[0]==200
        assert len(json.loads(request("/api/v1/documents")[1]))==1
        assert request("/api/v1/documents/"+doc["id"]+"/verify","POST")[0]==200
        cli=repo/"target/debug/documents"
        result=json.loads(subprocess.check_output([cli,"import",fixture],env=env));assert not result["created"]
        assert json.loads(subprocess.check_output([cli,"verify",doc["id"]],env=env))==doc
        assert len(json.loads(subprocess.check_output([cli,"list"],env=env)))==1
        assert fixture.read_bytes()==data
        assert request("/api/v1/documents/import","POST",b"\x00\xff",True,"bad.bin")[0]==400
        assert request("/api/v1/documents/import","POST",b"x"*(16*1024*1024+1),True,"large.txt")[0]==413
        assert request("/api/v1/documents/import","POST",b"abc",True,"../escape")[0]==400
        assert len(json.loads(request("/api/v1/documents")[1]))==1
        assert (root/"objects"/doc["id"]/"original").read_bytes()==data
        print("PASS: HTTP, static UI delivery, auth, bounds, filename, duplicate, CLI interoperability, checksum, unchanged synthetic source")
    finally:
        server.terminate();server.wait(timeout=5)
