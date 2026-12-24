from pathlib import Path
import os, subprocess, tempfile
from arte import Image, ImageDraw, font, scene, raw, sprite, titles, cover

os.chdir(Path(__file__).resolve().parent)
out = Path('../dist/PocketArcade').resolve()
for sub in ('ROMs','Capas/gba'):
    (out/sub).mkdir(parents=True,exist_ok=True)
labels = Image.new('RGB',(94,45),'#16142f')
for index,msg in enumerate(('A  JOGAR','FIM   A REPETE','VENCEU!   A')):
    ImageDraw.Draw(labels).text((47,7+15*index),msg,font=font(10),anchor='mm',fill='#ffec82')

for i,name in enumerate(titles):
    with tempfile.TemporaryDirectory() as tmp:
        p=Path(tmp)
        bg=scene(i)
        art=cover(i,bg)
        art.save(out/'ROMs'/(name+'.png'))
        art.save(out/'Capas/gba'/(name.lower().replace(' ','-')+'.png'))
        # RetroNox recognizes these eight header bytes. No cartridge logo.
        asm = """.syntax unified
.arm
.section .boot,"ax"
.global _start
_start:
 b reset
 .byte 0x24,0xff,0xae,0x51,0x69,0x9a,0xa2,0x21
 .org 192
reset:
 mov sp, #0x03000000
 add sp, sp, #0x7f00
 b game
.section .rodata
"""
        for sym,im in [('bg',bg),('hero',sprite(i)),('gem',sprite(3)),('labels',labels)]:
            f=p/sym
            f.write_bytes(raw(im))
            asm+=f'.global {sym}\n{sym}: .incbin "{f}"\n'
        (p/'boot.s').write_text(asm)
        (p/'rom.ld').write_text('SECTIONS { . = 0x08000000; .text : { *(.boot) *(.text*) *(.rodata*) } /DISCARD/ : { *(.ARM.exidx*) } }')
        subprocess.run(['clang','--target=arm-none-eabi','-mcpu=arm7tdmi','-marm','-O2',
                        '-ffreestanding','-nostdlib','-fuse-ld=lld','-DGAME='+str(i),
                        'game.c',p/'boot.s','-Wl,--oformat=binary','-T',p/'rom.ld','-o',p/'game'],check=True)
        data=bytearray((p/'game').read_bytes())
        data[160:178]=name.replace(' ','').upper().encode()[:12].ljust(12)+f'CNX{i}CA'.encode()
        data[178]=0x96
        data[189]=(-sum(data[160:189])-25)&255
        (out/'ROMs'/(name+'.gba')).write_bytes(data.ljust(131072,b'\xff'))
