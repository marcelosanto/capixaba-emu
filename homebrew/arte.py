"""Arte original em pixels, saída BGR555 para o modo 3."""
import random, struct
from PIL import Image, ImageDraw, ImageFont

titles = ['Pixel Kingdom', 'Star Dash', 'Retro Racing', 'Crystal Blocks']
colors = ['#ffe473', '#6fffea', '#ff9264', '#d7ff95']
sprites = [
"""...yyyyy....
..ywwwwyy...
.yywwyyyyo..
.kkkkkkkkkk.
.kwwkkwwkkk.
..kkkkkkkk..
.rrrrrrrr...
rrrbbbbbyy..
.rbbwwbbb...
..bbbbbbb...
..kk...kk...
.ooo...ooo..""",
""".....ww.....
.....ww.....
....wccw....
....wbbw....
...wwbbw....
..rwwwwwr...
.rrwccccwrr.
rrwwbbbbwwrr
wwbbbyybbbww
wbb.yrry.bbw
....orr o....
.....rr.....""".replace(' ',''),
"""...rrrrrr...
..rwwwwwwr..
..rbbbb bbr..
.krccccccrk.
.krbbbb bbrk.
..rwwwwwwr..
..rrrrrrrr..
.krrrrrrrrk.
.krbbbb bbrk.
..ryyrryyr..
..wwwwwwww..
..kk....kk..""".replace(' ',''),
"""...wwwwww...
..wccwwccw..
.wcccwwcccw.
wcccwwwwcccw
wwwwwwwwwwww
.cccwwwwccc.
.ccccwwcccb.
..bccwwccb..
...bbc cbb...
....bbbb....
.....bb.....
............""".replace(' ','')]
palette = dict(k='#201435',w='#fff9ec',y='#ffdc4e',o='#ef882e',r='#f93b62',b='#4746ba',c='#4fffe7')

def font(s):
    return ImageFont.truetype('DejaVuSansMono-Bold.ttf', s)

def sprite(i):
    im = Image.new('RGB',(12,12))
    for y,row in enumerate(sprites[i].splitlines()):
        assert len(row)==12, row
        for x,c in enumerate(row):
            if c!='.': im.putpixel((x,y),Image.new('RGB',(1,1),palette[c]).getpixel((0,0)))
    return im

def scene(i):
    rng=random.Random(81+i)
    im=Image.new('RGB',(240,160))
    d=ImageDraw.Draw(im)
    def box(x,y,w,h,c): d.rectangle((x,y,x+w-1,y+h-1),fill=c)
    start,end=[((41,41,117),(255,163,122)),((9,7,48),(83,22,121)),
               ((41,25,98),(252,98,143)),((16,12,54),(44,77,112))][i]
    for y in range(160):
        t=min(1,(y//4)*4/112)
        box(0,y,240,1,tuple(round(a+(b-a)*t) for a,b in zip(start,end)))
    for _ in range(125):
        x,y=rng.randrange(240),rng.randrange(16,160)
        box(x,y,1,1,'#b5e9ff')
        if x%11==0: box(x-1,y,3,1,'white');box(x,y-1,1,3,'white')
    if i==1:
        d.ellipse((139,31,211,103),fill='#ec6797')
        d.ellipse((146,31,211,97),fill='#ffad84')
        d.polygon([(116,90),(190,56),(231,46),(185,67)],fill='#fcdd87')
        d.polygon([(119,90),(191,64),(231,46),(188,70)],fill='#b24991')
    if i in (0,2):
        d.ellipse((99,28,141,70),fill='#ffdf92')
        for y in range(49,70,5):box(97,y,47,2,'#ff9577')
        for off,col in [(0,'#67509a'),(21,'#382e70')]:
            for x in range(-25,270,29):
                h=rng.randrange(38,69)+off
                d.polygon([(x-30,113),(x,h),(x+45,113)],fill=col)
    if i==0:
        for x,y in [(156,61),(197,61),(176,42)]:
            box(x,y,16,67,'#282052')
            d.polygon([(x-3,y),(x+8,y-17),(x+18,y)],fill='#ae3869')
            box(x+6,y+5,4,8,'#ffdb88')
            box(x+8,y-25,1,10,'white');box(x+9,y-25,8,4,'#fc556d')
        box(158,81,51,34,'#292552')
        for x in range(0,240,6):
            box(x,rng.randrange(96,112),6,26,'#117975')
        box(0,116,240,44,'#3d2051')
        for x in range(0,240,8):
            box(x,116,8,rng.randrange(6,14),'#1a9990')
            box(x,116,8,4,'#93ed82')
            box(x,128+rng.randrange(9),4,2,'#733765')
    if i==2:
        box(0,78,240,82,'#18364d')
        for x in list(range(0,58,7))+list(range(182,240,7)):
            h=rng.randrange(24,65);box(x,h,7,90,'#1d163d')
            for y in range(h+2,133,6): box(x+1,y,3,2,rng.choice(['#ef5a88','#634e97','#ffd388']))
        box(57,16,126,144,'#eeeaff');box(61,16,118,144,'#373050')
        for y in range(16,160,14):
            for x in (57,179):box(x,y,4,7,'#ff4260')
        for x in (100,139):box(x,16,1,144,'#605576')
    if i==3:
        for x in (8,200):
            for y in (32,81,118):
                d.polygon([(x,y+12),(x+12,y),(x+26,y+12),(x+12,y+31)],fill='#514ca1')
                d.polygon([(x,y+12),(x+12,y),(x+12,y+31)],fill='#7372c4')
    box(0,0,240,16,'#120f2c')
    d.text((6,1),titles[i].upper(),font=font(11),fill=colors[i])
    box(0,141,240,19,'#120f2c')
    prompt=['A PULAR    PEGUE AS JOIAS','A ATIRAR    DIRECIONAL MOVER','DIRECIONAL TROCAR DE FAIXA','A INVERTER +    APAGUE TUDO'][i]
    d.text((120,150),prompt,font=font(10),anchor='mm',fill='white')
    return im

def raw(im):
    return b''.join(struct.pack('<H',(r>>3)|((g>>3)<<5)|((b>>3)<<10)) for r,g,b in im.getdata())

def cover(i,im):
    art=im.crop((60,16,180,136)).resize((512,512),Image.Resampling.NEAREST)
    d=ImageDraw.Draw(art)
    hero=sprite(i).resize((192,192),Image.Resampling.NEAREST)
    mask=hero.convert('L').point(lambda p: 255 if p else 0)
    art.paste('#100d32',(167,167,359,359),mask)
    art.paste(hero,(160,158),mask)
    d.rectangle((0,0,511,42),fill='#130f29')
    d.text((256,21),'C A P I X A B A   /   0'+str(i+1),font=font(21),anchor='mm',fill=colors[i])
    for y in range(354,512):
        if y%4 or y>378:d.line((0,y,511,y),fill='#130f29')
    d.text((256,412),titles[i].upper(),anchor='mm',fill=colors[i],font=font(57),stroke_width=1)
    d.text((256,477),'P O C K E T   A R C A D E',anchor='mm',font=font(19),fill='white')
    return art
