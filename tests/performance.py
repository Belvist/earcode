"""Measure the time from browser input to decoded pixels. Uses only a loopback test page."""
from editor_controls import select_surface
import os, statistics, subprocess, tempfile, threading
from pathlib import Path
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from playwright.sync_api import sync_playwright

class Site(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header('Content-Type','text/html')
        self.end_headers()
        self.wfile.write(b'''<body style="margin:0;background:white"><input autofocus
          style="width:90%;height:60px;caret-color:transparent"
          oninput="document.body.style.background=this.value.length%2?'black':'white'">''')
    def log_message(self, *args):pass

with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(('127.0.0.1',0),Site) as site:
    (Path(tmp)/'project').mkdir()
    threading.Thread(target=site.serve_forever,daemon=True).start()
    (Path(tmp)/'project'/'demo.js').write_text('let app = 1')
    child=subprocess.Popen([os.getenv('EARAI_EXE','target/release/earai'),'--web',tmp+'/project'],
        env={**os.environ,'EARAI_HOME':tmp+'/.data'},stdout=subprocess.PIPE,text=True)
    try:
        with sync_playwright() as pw:
            engine=pw.webkit.launch()
            p=engine.new_page(viewport={'width':1320,'height':810})
            p.goto(child.stdout.readline().strip())
            select_surface(p, 'canvas')
            p.fill('#launchUrl',f'http://127.0.0.1:{site.server_port}')
            p.press('#launchUrl','Enter')
            p.wait_for_selector('#livePage[src]')
            p.wait_for_timeout(850)
            p.locator('#livePage').click(position={'x':60,'y':26})
            p.evaluate('''()=>{
              window.ctx=document.createElement('canvas').getContext('2d',{willReadFrequently:true})
              window.pixel=()=>{const im=document.querySelector('#livePage');if(!im.complete)return -1
              ctx.drawImage(im,50,142,1,1,0,0,1,1);return ctx.getImageData(0,0,1,1).data[0]}
            }''')
            samples=[]
            for i in range(12):
                p.wait_for_timeout(60+(i*71)%150)
                p.evaluate('window.t0=performance.now()')
                p.keyboard.insert_text('a')
                p.wait_for_function('''white=>{const c=pixel();if(c>=0&&(white?c>240:c<10)){
                  window.duration=performance.now()-t0;return true}}''',arg=i%2==1,timeout=3000)
                samples.append(round(p.evaluate('duration')))
            assert len(samples)==12
            assert statistics.median(samples) > 0
            assert statistics.median(samples) < 1000
            assert max(samples) < 3000
            print('WebKit input to decoded pixels (ms):',samples,'median',statistics.median(samples))
            engine.close()
    finally:
        child.terminate()
        child.wait()
        site.shutdown()
