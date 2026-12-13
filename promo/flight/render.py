"""Deterministic 24-second motion master. Preview with --check before encoding."""
import sys,subprocess
from pathlib import Path
from playwright.sync_api import sync_playwright
root=Path(__file__).resolve().parent
fps=30
with sync_playwright() as pw:
    engine=pw.chromium.launch(args=['--disable-background-timer-throttling'])
    page=engine.new_page(viewport={'width':1920,'height':1080})
    errors=[]
    page.on('pageerror',lambda e:errors.append(e.message))
    page.goto((root/'index.html').as_uri()+'?render')
    page.evaluate('''async()=>{await document.fonts.ready;await Promise.all([...document.images].map(i=>i.decode()))}''')
    def frame(t):
        page.evaluate('(t)=>window.seek(t)',t)
        assert not errors,errors
        return page.screenshot(type='jpeg',quality=96)
    if '--check' in sys.argv:
        for i,t in enumerate([.08,.62,1.35,1.99,3.78,4.78,6.16,6.95,7.97,9.24,9.61,10.96,11.78,12.45,13.58,14.55,15.59,16.8,17.72,18.25,19.55,20.67,21.5,23]):
            Path(f'/tmp/flight-cut-{i:02}.jpg').write_bytes(frame(t))
        subprocess.run(['ffmpeg','-loglevel','error','-y','-i','/tmp/flight-cut-%02d.jpg','-vf','scale=366:206,tile=4x6:padding=4:color=gray','-frames:v','1','/tmp/flight-cut.png'],check=True)
    else:
        cmd=['ffmpeg','-v','error','-y','-f','image2pipe','-framerate',str(fps),'-i','pipe:0','-i',str(root/'assets/flight.wav'),
             '-c:v','libx264','-threads','5','-preset','veryfast','-crf','16','-maxrate','14M','-bufsize','28M','-af','volume=-1.4dB','-vf','scale=in_range=full:out_range=tv:out_color_matrix=bt709,format=yuv420p','-colorspace','bt709','-color_primaries','bt709','-color_trc','bt709','-c:a','aac','-b:a','192k','-movflags','+faststart','-t','24',str(root/'EARAI-12A.mp4')]
        pipe=subprocess.Popen(cmd,stdin=subprocess.PIPE)
        for n in range(24*fps):
            pipe.stdin.write(frame(n/fps))
            if n%120==0:print(n,flush=True)
        pipe.stdin.close()
        assert pipe.wait()==0
    engine.close()
