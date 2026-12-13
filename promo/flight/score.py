"""Original 120 BPM boarding music, four note motif, printer and gate mechanisms."""
from pathlib import Path
import numpy as np, wave, struct, zlib
from scipy.signal import butter,sosfilt
D=24
assets=Path(__file__).resolve().parent/'assets'
r=np.random.default_rng(448)
sr=48000
out=np.zeros((D*sr,2))
tau=np.pi*2
def put(at,x,amp=1,pan=0):
 i=int(at*sr)
 if i>=len(out):return
 n=min(len(out)-i,len(x))
 out[i:i+n,:]+=x[:n,None]*amp*np.sqrt([1-pan,1+pan])
def time(d):return np.arange(int(sr*d))/sr
def hz(k):return 440*2**((k-69)/12)
def noise(t,h,l):
 x=sosfilt(butter(3,[h,l],fs=sr,btype='bandpass',output='sos'),r.standard_normal(len(t)))
 return x/np.std(x)
def note(at,k,d=.72,amp=.12,pan=0):
 t=time(d);a=tau*hz(k)*t
 x=(np.sin(a+2*np.exp(-17*t)*np.sin(2.002*a))+.29*np.sin(a*1.004)+.15*np.sin(3.001*a))*(1-np.exp(-500*t))*np.exp(-5*t/d)*np.minimum(1,(d-t)*80)
 for n,g in enumerate([1,.23,.10]):put(at+.375*n,x,amp*g,pan*(-1)**n)
def hit(at,amp=.5):
 t=time(.51)
 put(at,np.sin(tau*(48*t+3.6*(1-np.exp(-t*37))))*np.exp(-11*t),amp)
def click(at,amp=.06,pan=0):
 t=time(.08)
 put(at,(noise(t,1200,7100)+np.sin(tau*1100*t))*np.exp(-115*t),amp,pan)
def rush(end,d=.44,amp=.1):
 t=time(d)
 put(end-d,(noise(t,240,4200)*.23+noise(t,90,390))*(t/d)**2*np.minimum(1,(d-t)*55),amp)
for at in [.0,.61,16.54,17.15]:
 for j in range(14):
  click(at+.021*j,.038+.022*(j%3),-.38+j*.05)
 hit(at+.245,.35)
 t=time(.34);put(at,noise(t,500,3900)*np.sin(t*np.pi/.34)**2,.032)
for k,at in [(79,.26),(76,.87),(79,18.1),(83,18.53),(86,21.17),(90,21.54)]:note(at,k,1.94,.18)
chords=[[47,54,57,62,66],[43,50,54,59,62],[40,47,54,55,59],[45,52,57,59,64]]
for i in range(12):
 c=chords[i%4]
 at=i*2
 if i==2 or i==8: continue
 for j,k in enumerate(c[1:]):
  t=time(2.25)
  env=np.minimum(1,t*5)*np.minimum(1,(2.25-t)*2.5)
  put(at+.012*j,env*np.sin(tau*t*hz(k))*.039,1,j*.5-.75)
 if i in (0,1,11):continue
 for n,step in enumerate([0,3,6]):
  t=time([.66,.55,.37][n]);f=hz(c[0]-12+(12 if n==1 else 0))
  put(at+step*.25,(np.sin(tau*f*t)+.25*np.sin(2*tau*f*t))*np.minimum(1,t*120)*np.minimum(1,(t[-1]-t)*20)*np.exp(-1.65*t),.27)
 for j in [0,1,3,4,6,7]:
  note(at+j*.25,c[[1,3,4,2,3,1,2,4][j]]+12,.35 if j%2 else .6,.067+.023*(j%2),.35*(-1)**j)
 for j in [0,3,4,7]:
  hit(at+j*.25,.46 if not j%2 else .21)
 for j in [2,6]:
  t=time(.18)
  put(at+j*.25,noise(t,680,9100)*np.exp(-26*t)+1.1*np.sin(200*tau*t)*np.exp(-32*t),.095)
 for j in range(16):
  t=time(.07);put(at+j*.125,noise(t,8000,13500)*np.exp(-78*t),.044 if j%4==2 else .013,.33*(-1)**j)
for at in [1.51,3.55,4.52,6,7.78,9.51,11.5,13.1,14.48,16.5,18.5,20.92,21.12]:
 hit(at,.34);click(at,.115)
for at in [1.5,4.52,6,9.5,11.5,14.55,16.5,18.5,21.04]:rush(at)
for at in [4.53,5.04]:
 t=time(.19);put(at,np.tanh(3*np.sin(2*np.pi*220*t))*np.minimum(1,t*130)*np.minimum(1,(.19-t)*70),.11)
for i in range(16):click(17.63+i*.049,.051)
t=time(3.07);put(19.35,noise(t,80,680)*np.sin(np.pi*t/3.07)**6,.076)
for k in [47,54,59,62,66,71]:note(21.07,k,2.75,.085)
out=np.tanh(out*1.82)*.86
out[-sr:]*=np.linspace(1,0,sr)[:,None]
with wave.open(str(assets/'flight.wav'),'wb') as f:
 f.setparams((2,2,sr,len(out),'NONE',''))
 f.writeframes((out*32767).astype('<i2').tobytes())
# Small deterministic single-channel film grain.
def block(key,data):
 return struct.pack('>I',len(data))+key+data+struct.pack('>I',zlib.crc32(key+data))
v=r.integers(0,256,(256,256),dtype='uint8')
(assets/'grain.png').write_bytes(b'\x89PNG\r\n\x1a\n'+block(b'IHDR',struct.pack('>2I5B',256,256,8,0,0,0,0))+block(b'IDAT',zlib.compress(b''.join(b'\0'+row.tobytes() for row in v)))+block(b'IEND',b''))
