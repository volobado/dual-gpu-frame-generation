# Icon: two graphics card fans linked like an infinity sign
import math
from PIL import Image, ImageDraw, ImageFilter
S=1024
def grad(a,b):
    g=Image.linear_gradient("L").resize((S,S)); return Image.composite(Image.new("RGBA",(S,S),b),Image.new("RGBA",(S,S),a),g)
def lay(f):
    m=Image.new("L",(S,S),0); f(ImageDraw.Draw(m)); return m
im=Image.new("RGBA",(S,S))
im.paste(grad((38,46,72,255),(12,14,26,255)),(0,0),lay(lambda d:d.rounded_rectangle((24,24,1000,1000),220,fill=255)))
R,W=262,66; L,Q=(332,512),(692,512)
def ring(c): return lay(lambda d:d.ellipse((c[0]-R,c[1]-R,c[0]+R,c[1]+R),outline=255,width=W))
def fan(c,ph):
    def f(d):
        for k in range(5):
            a=ph+k*2*math.pi/5; p=[]
            for i in range(21): t=i/20; r=40+t*122; p.append((c[0]+r*math.cos(a+t*.75),c[1]+r*math.sin(a+t*.75)))
            for i in range(20,-1,-1): t=i/20; r=40+t*122; p.append((c[0]+r*math.cos(a+t*.75+.25+.4*t),c[1]+r*math.sin(a+t*.75+.25+.4*t)))
            d.polygon(p,fill=255)
        d.ellipse((c[0]-46,c[1]-46,c[0]+46,c[1]+46),fill=255)
    return lay(f)
G=grad((150,255,120,255),(30,190,110,255)); O=grad((110,215,255,255),(60,110,255,255))
glow=Image.new("RGBA",(S,S))
glow.paste(G,(0,0),ring(L)); glow.paste(O,(0,0),ring(Q))
im.alpha_composite(Image.composite(glow.filter(ImageFilter.GaussianBlur(38)),Image.new("RGBA",(S,S)),lay(lambda d:d.rounded_rectangle((24,24,1000,1000),220,fill=255))))
im.paste(G,(0,0),fan(L,.2)); im.paste(O,(0,0),fan(Q,.9))
im.paste(G,(0,0),ring(L)); im.paste(O,(0,0),ring(Q))
# Upper crossing: green over blue, lower one the other way round, like chain links
top=lay(lambda d:d.rectangle((400,300,624,511),fill=255)); m=Image.composite(ring(L),Image.new("L",(S,S)),top); im.paste(G,(0,0),m)
im.resize((256,256),Image.LANCZOS).save("assets/icon.png")
im.save("assets/icon.ico",sizes=[(n,n) for n in (16,20,24,32,40,48,64,128,256)])
p=Image.new("RGB",(640,300),(60,90,130)); x=10
for n in (256,128,64,48,32,16): t=im.resize((n,n),Image.LANCZOS); p.paste(t,(x,20),t); x+=n+12
p.save("shots/icon_preview.png")
