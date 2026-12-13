"""Read actual browser pixels, not a preference or a mock response."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import os, subprocess, tempfile, threading
from pathlib import Path
from playwright.sync_api import sync_playwright

class Site(BaseHTTPRequestHandler):
    def log_message(self,*args): pass
    def do_GET(self):
        self.send_response(200)
        self.send_header('Content-Type','text/html')
        self.end_headers()
        self.wfile.write(b'''<!doctype html><title>Pixel test</title>
        <style>body{margin:0;background:white;color:#202020;font:14px system-ui}
        canvas{display:block;width:180px;height:40px}
        button{position:absolute;left:210px;top:50px;width:70px;height:34px}</style>
        <canvas width="360" height="80"></canvas>
        <button onclick="document.title='Clicked'">Change</button>
        <p>Type at 14px</p><p style="font-size:12px">Type at 12px</p>
        <input aria-label="Name" oninput="document.title=this.value">
        <script>const c=document.querySelector("canvas").getContext("2d")
        const line=devicePixelRatio>1?1:2;for(let x=0;x<360;x+=line*2){c.fillStyle="#000";c.fillRect(x,0,line,40);c.fillStyle="#ff4000";c.fillRect(x,40,line,40)}
        </script>''')

dpr=int(os.getenv("DPR","2"))
with tempfile.TemporaryDirectory() as tmp,ThreadingHTTPServer(('127.0.0.1',0),Site) as site:
    threading.Thread(target=site.serve_forever,daemon=True).start()
    (Path(tmp)/'app.js').write_text('const name = "EARAI"')
    proc=subprocess.Popen([os.getenv('EARAI_EXE','target/release/earai'),'--web',tmp],stdout=subprocess.PIPE,text=True,env={**os.environ,'EARAI_HOME':tmp+'/.profile'})
    try:
        with sync_playwright() as pw:
            engine=(pw.chromium if os.getenv('CHROMIUM') else pw.webkit).launch()
            page=engine.new_page(viewport={'width':1360,'height':840},device_scale_factor=dpr)
            errors=[]
            page.on('pageerror',lambda e:errors.append(e.message))
            page.goto(proc.stdout.readline().strip())
            page.set_default_timeout(9000)
            page.fill('#launchUrl',f'http://127.0.0.1:{site.server_port}')
            page.press('#launchUrl','Enter')
            page.wait_for_selector('#livePage[src]')
            # Wait until the frame is captured at (at least) display
            # resolution, plus time for the lossless polish frame.
            page.wait_for_function(f"()=>{{const im=document.querySelector('#livePage');return im.naturalWidth>=Math.round(im.clientWidth*{dpr}*0.98)}}")
            page.wait_for_timeout(600)
            def measure():
                return page.locator('#livePage').evaluate('''im=>{
                    // Sample at natural resolution (no rescaling): the
                    // canvas element occupies the top-left 360x80 natural
                    // pixels with 1px black/white stripes.
                    const c=document.createElement("canvas")
                    c.width=im.naturalWidth;c.height=im.naturalHeight
                    const ctx=c.getContext('2d')
                    ctx.drawImage(im,0,0)
                    const row=ctx.getImageData(0,20,360,1).data
                    let diff=0
                    for(let i=0;i<359;i+=2)diff+=Math.abs(row[i*4]-row[(i+1)*4])
                    return {css:im.clientWidth,pixels:im.naturalWidth,contrast:Math.round(diff/180)}
                }''')
            result=measure()
            print('EARAI',dpr,result,flush=True)
            page.locator('#livePage').screenshot(path='/tmp/earai-browser-detail.png')
            assert result['contrast']>=245 and result['pixels']>=round(result['css']*dpr*0.98),result
            page.click('#pageZoom')
            page.click('[data-web=larger]')
            page.click('[data-web=larger]')
            page.keyboard.press('Escape')
            assert not page.is_visible('#zoomMenu')
            assert page.inner_text('#pageZoom')=='125%'
            page.wait_for_function('(width)=>document.querySelector("#livePage").naturalWidth===width',arg=round(result['css']/1.25)*dpr)
            page.locator('#livePage').click(position={'x':305,'y':81})
            page.wait_for_selector('#webTabs .showing:has-text("Clicked")')
            page.keyboard.press('Control+0')
            page.wait_for_selector('#pageZoom:has-text("100%")')
            page.set_viewport_size({'width':1232,'height':787})
            page.wait_for_timeout(1000)
            assert measure()['contrast']>=245,measure()
            assert not errors,errors
            engine.close()
    finally:
        proc.terminate()
        proc.wait(timeout=5)
        site.shutdown()
