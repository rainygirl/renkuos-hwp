"""Private Fusion network worker and loopback-only RenkuHWP client."""
import argparse
import ipaddress
import hashlib
import queue
import re
import secrets
import struct
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import pymupdf

def convert(data, wanted):
    paths = {}
    with pymupdf.open(stream=data, filetype="pdf") as doc:
        if len(doc) != 1:
            raise ValueError("expected one sample page")
        for font, _, kind, *_ in doc[0].get_fonts():
            if kind != "Type3":
                continue
            def ref(key):
                return int(doc.xref_get_key(font, key)[1].split()[0])
            names = re.findall(r'/HFT\d+', doc.xref_object(ref('Encoding')))
            objs = dict(re.findall(r'(/HFT\d+) (\d+) 0 R', doc.xref_object(ref('CharProcs'))))
            for line in doc.xref_stream(ref('ToUnicode')).decode().splitlines():
                if not re.match(r'^<[0-9a-fA-F]{2}>', line):
                    continue
                seq = [int(h,16) for h in re.findall('<([0-9a-fA-F]+)>',line)]
                for i in range(seq[0],seq[-2]+1):
                    code = seq[-1]+i-seq[0]
                    if code not in wanted:
                        continue
                    ops = doc.xref_stream(int(objs[names[i]])).decode().split('d1')[1].split()
                    if ops.pop() != 'f':
                        raise ValueError("paint")
                    buf, args = bytearray(), []
                    for token in ops:
                        if token in ('m','l','c','h'):
                            if len(args) != {'m':2,'l':2,'c':6,'h':0}[token]:
                                raise ValueError("operands")
                            buf.extend(token.encode()+struct.pack('<'+'h'*len(args), *args))
                            args.clear()
                        else:
                            args.append(int(token))
                    if not args and not buf:
                        # Some Hanword HFT faces map non-KS syllables to empty Type 3 programs.
                        paths[code] = struct.pack('<HH', code, 0)
                        continue
                    if args or not 0 < len(buf) <= 16384:
                        raise ValueError("path")
                    paths[code] = struct.pack('<HH',code,len(buf))+buf
    if set(paths) != wanted:
        raise ValueError(f"Hanword returned {len(paths)}/{len(wanted)} HFT glyphs")
    return b''.join(paths.values())

jobs = queue.Queue(8)
pending = {}
lock = threading.Lock()
token = secrets.token_hex(16)

class Handler(BaseHTTPRequestHandler):
    timeout = 8
    def log_message(self,*args):
        pass
    def reply(self,code=200,data=b''):
        self.send_response(code)
        self.send_header('Content-Length',str(len(data)))
        self.end_headers()
        self.wfile.write(data)
    def dispatch(self):
        if self.headers.get('Origin') or self.headers.get('Sec-Fetch-Site'):
            return self.reply(403)
        worker = self.server.worker
        if self.client_address[0] != (opts.guest if worker else '127.0.0.1'):
            return self.reply(403)
        prefix = '/'+token+'/' if worker else '/'
        if not self.path.startswith(prefix):
            return self.reply(404)
        name = self.path[len(prefix):]
        if self.command == 'GET' and worker:
            if name == 'worker.ps1':
                return self.reply(200,Path(__file__).with_name('worker.ps1').read_bytes())
            if name == 'next':
                try:
                    key, job = jobs.get(timeout=3)
                except queue.Empty:
                    return self.reply()
                with lock:
                    active = key in pending
                return self.reply(200,job if active else b'')
        if self.command != 'POST':
            return self.reply(404)
        size = int(self.headers.get('Content-Length','0'))
        if not 0<size<=(2**20 if worker else 514):
            return self.reply(400)
        data = self.rfile.read(size)
        if worker:
            if name == 'version':
                print('Hanword',data[:50],flush=True)
                return self.reply()
            with lock:
                q = pending.pop(name,None)
            if q is not None:
                q.put(data)
            return self.reply()
        if name != 'render' or not re.fullmatch(rb'[0-2] (?:[a-f0-9]{4}){1,128}', data):
            return self.reply(400)
        codes = {int(data[i:i+4],16) for i in range(2,len(data),4)}
        if not all(0xac00<=c<=0xd7a3 for c in codes):
            return self.reply(400)
        key = secrets.token_hex(8)
        q = queue.Queue(1)
        with lock:
            pending[key] = q
        try:
            jobs.put_nowait((key,key.encode()+b' '+data))
            result = convert(q.get(timeout=5), codes)
            print('Rendered face',int(data[:1]),'glyphs',len(codes),flush=True)
            return self.reply(200,result)
        except (queue.Full, queue.Empty):
            return self.reply(503)
        except Exception as e:
            print(type(e).__name__,str(e)[:120],flush=True)
            return self.reply(502)
        finally:
            with lock:
                pending.pop(key,None)
    do_POST = do_GET = dispatch

if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--host',default='172.16.176.1')
    parser.add_argument('--guest',default='172.16.176.128')
    opts = parser.parse_args()
    for ip in (opts.host,opts.guest):
        if not ipaddress.IPv4Address(ip).is_private or ip=='0.0.0.0':
            parser.error("use private addresses")
    windows = ThreadingHTTPServer((opts.host,8753), Handler)
    windows.worker = True
    client = ThreadingHTTPServer(('127.0.0.1',8754), Handler)
    client.worker = False
    threading.Thread(target=windows.serve_forever,daemon=True).start()
    print(f'http://{opts.host}:8753/{token}/',flush=True)
    worker = Path(__file__).with_name('worker.ps1').read_bytes()
    print("worker.ps1 SHA256",hashlib.sha256(worker).hexdigest(),flush=True)
    try:
        client.serve_forever()
    except KeyboardInterrupt:
        windows.shutdown()
