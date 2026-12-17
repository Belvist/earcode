"""Measure displayed frames during sustained scrolling, including how fast the last input arrives."""
from editor_controls import select_surface
import json, os, subprocess, tempfile, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from playwright.sync_api import sync_playwright

class Page(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header('Content-Type','text/html')
        self.end_headers()
        self.wfile.write(b'''<style>body{margin:0;color:white;background:#101010;font:16px system-ui}div{height:52px;border-bottom:1px solid #777}</style>
        <main></main><output style="position:fixed;top:0;right:20px;background:black"></output>
        <script>
        document.querySelector('main').innerHTML=Array.from({length:600},(_,i)=>'<div>row '+i+' &nbsp; '+('a dense row of code and numbers '+i+' ').repeat(5)+'</div>').join('')
        let cnt=0
        function animate(){document.querySelector('output').textContent=++cnt; requestAnimationFrame(animate)}
        animate()
        addEventListener('scroll',()=>document.title='scroll-'+scrollY)
        </script>''')
    def log_message(self,*args):pass

with tempfile.TemporaryDirectory() as tmp,ThreadingHTTPServer(('127.0.0.1',0),Page) as site:
    (Path(tmp)/'project').mkdir()
    threading.Thread(target=site.serve_forever,daemon=True).start()
    app=subprocess.Popen([os.getenv('EARAI_EXE','target/release/earai'),'--web',tmp+'/project'],
        env={**os.environ,'EARAI_HOME':tmp+'/.profile'},stdout=subprocess.PIPE,text=True)
    try:
        with sync_playwright() as pw:
            b=(pw.chromium if os.getenv("CHROMIUM") else pw.webkit).launch()
            p=b.new_page(viewport={'width':1320,'height':810},device_scale_factor=int(os.getenv("DPR","1")),has_touch=bool(os.getenv('CHROMIUM')))
            p.goto(app.stdout.readline().strip())
            select_surface(p, 'canvas')
            p.fill('#launchUrl',f'http://127.0.0.1:{site.server_port}')
            p.press('#launchUrl','Enter')
            p.wait_for_selector('#livePage[src]')
            p.wait_for_timeout(850)
            result=p.evaluate('''async()=>{
              const im=document.querySelector('#livePage'), times=[]
              let start=performance.now(),last=start,n=0
              const count=()=>{times.push(performance.now()-last);last=performance.now()}
              im.addEventListener('load',count)
              const timer=setInterval(()=>{
                const r=im.getBoundingClientRect()
                im.dispatchEvent(new WheelEvent('wheel',{deltaY:24,clientX:r.left+150,clientY:r.top+120,cancelable:true}))
                n++
              },8)
              await new Promise(r=>setTimeout(r,3200))
              clearInterval(timer)
              const duration=performance.now()-start
              im.removeEventListener('load',count)
              times.push(performance.now()-last)
              return {events:n, frameCount:times.length-1, fps:Math.round((times.length-1)*1000/duration),maxGap:Math.round(Math.max(...times))}
            }''')
            p.wait_for_timeout(850)
            title=p.locator('#webTabs .showing').inner_text().strip()
            print(result,title,flush=True)
            assert title.startswith("scroll-") and int(title.split('-')[1])>=result['events']*24*.9,title
            assert result['frameCount']>=15 and result['maxGap']<1500,result
            if os.getenv('CHROMIUM'):
                # Exercise real touch input and require a live scroll before lifting the finger.
                p.set_viewport_size({'width':390,'height':844})
                select_surface(p, 'web')
                p.wait_for_selector('#livePage:visible')
                p.wait_for_timeout(650)
                box=p.locator('#livePage').bounding_box()
                session=p.context.new_cdp_session(p)
                def touch(kind,fraction=None):
                    points=[] if fraction is None else [{
                        'x':box['x']+box['width']*.4,'y':box['y']+box['height']*fraction,'id':1}]
                    session.send('Input.dispatchTouchEvent',{'type':kind,'touchPoints':points})
                def offset():
                    return int(p.locator('#webTabs .showing').inner_text().strip().split('-')[1])
                before=offset()
                touch('touchStart',.8)
                for i in range(1,16):
                    touch('touchMove',.8-i*.035)
                    p.wait_for_timeout(12)
                p.wait_for_timeout(490)
                during=offset()
                touch('touchEnd')
                assert during-before>50,(box,before,during)
                print('Touch scrolling before release PASS',before,during)
            b.close()
    finally:
        app.terminate()
        app.wait(timeout=6)
        site.shutdown()
