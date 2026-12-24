// Capixaba Pocket Arcade. No BIOS calls, no external runtime.
typedef unsigned short u16;
#define HW(a) (*(volatile u16 *)(a))
#define VRAM ((volatile u16 *)0x6000000)
#define RGB(r, g, b) ((r) | ((g) << 5) | ((b) << 10))
#define GOLD RGB(31, 26, 7)
#define RED RGB(31, 5, 10)
#define MINT RGB(5, 31, 26)
#define WHITE 32767
#define NAVY RGB(4, 3, 10)
extern const u16 bg[], hero[], gem[], labels[];
static void box(int x, int y, int w, int h, int color) {
  for (int j = 0; j < h; j++)
    for (int i = 0; i < w; i++) {
      int p = (j + y) * 240 + x + i;
      VRAM[p] = color < 0 ? bg[p] : color;
    }
}
static void draw(int x, int y, const u16 *src, int w, int h) {
  for (int j = 0; j < h; j++)
    for (int i = 0; i < w; i++) {
      u16 c = *src++;
      if (c)
        VRAM[(y + j) * 240 + x + i] = c;
    }
}
static int near(int a, int b, int r) { return a - b < r && b - a < r; }
static void waitframe(void) {
  while (HW(0x4000006) >= 160) {
  }
  while (HW(0x4000006) < 160) {
  }
}
static void toggle(unsigned *grid, int p) {
  unsigned mask = 1u << p;
  *grid ^= mask;
  if (p >= 5)
    *grid ^= mask >> 5;
  if (p < 20)
    *grid ^= mask << 5;
  if (p != 0 && p != 5 && p != 10 && p != 15 && p != 20)
    *grid ^= mask >> 1;
  if (p != 4 && p != 9 && p != 14 && p != 19 && p != 24)
    *grid ^= mask << 1;
}
static void puzzle(unsigned grid, int cursor) {
  for (int j = 0; j < 5; j++)
    for (int i = 0; i < 5; i++) {
      int p = j * 5 + i, x = 66 + i * 22, y = 33 + j * 21;
      box(x, y, 20, 20, p == cursor ? GOLD : NAVY);
      int on = grid & (1u << p);
      box(x + 2, y + 2, 16, 16, on ? RGB(11, 9, 23) : RGB(6, 6, 13));
      if (on)
        draw(x + 4, y + 4, gem, 12, 12);
    }
}
static void foe(int x, int y) {
  box(x + 2, y, 8, 9, RED);
  box(x, y + 3, 12, 4, RED);
  box(x + 3, y + 3, 6, 2, NAVY);
  box(x + 4, y + 8, 4, 2, GOLD);
}
void game(void) {
  int prev = 0;
  unsigned seed = 12345;
  for (;;) {
    HW(0x4000000) = 0x83;
    for (int i = 0; i < 38400; i++)
      VRAM[i] = bg[i];
    HW(0x4000000) = 0x403;
    int t = 0, started = 0, score = 0, end = 0;
    int y = 104, v = 0, g = 113, h = 202, x = 33, ey = 48, sy = 0, sx = 0;
    int lane = 1, op = 0, cy = 24, dash = 0, cursor = 12;
    unsigned grid = 0;
    toggle(&grid, 6);
    toggle(&grid, 8);
    toggle(&grid, 17);
    for (;;) {
      waitframe();
      int keys = (~HW(0x4000130)) & 1023, press = keys & ~prev;
      prev = keys;
      if (press & 8)
        break;
      if (end) {
        if (press & 1)
          break;
        continue;
      }
      if (!started && (keys & 0xf3)) {
        started = 1;
        box(73, 18, 94, 15, -1);
      }
      if (!started && t)
        continue;
      if (started)
        t = t < 0 ? 1 : t + 1;
      seed = seed * 1664525u + 1013904223u;
#if GAME == 0
      if (started) {
        box(x, y, 12, 12, -1);
        box(g, 82, 12, 12, -1);
        box(h, 104, 12, 12, -1);
        if ((press & 65) && y == 104)
          v = -9;
        if (t & 1) {
          y += v;
          v++;
          if (y >= 104) {
            y = 104;
            v = 0;
          }
        }
        if (keys & 16 && x < 88)
          x++;
        if (keys & 32 && x > 6)
          x--;
        if (--g < 2)
          g = 226;
        if (--h < 2)
          h = 226;
        if (near(x, g, 11) && near(y, 82, 12)) {
          score++;
          g = 226;
        }
        if (near(x, h, 10) && y > 94)
          end = 1;
      }
      draw(g, 82, gem, 12, 12);
      foe(h, 104);
      draw(x, y, hero, 12, 12);
#elif GAME == 1
      if (started) {
        box(x, y, 12, 14, -1);
        box(h, ey, 12, 12, -1);
        if (sy)
          box(sx, sy, 2, 6, -1);
        if (keys & 16 && x < 222)
          x += 2;
        if (keys & 32 && x > 5)
          x -= 2;
        if (keys & 64 && y > 34)
          y -= 2;
        if (keys & 128 && y < 128)
          y += 2;
        if (sy) {
          sy -= 3;
          if (sy < 17)
            sy = 0;
        }
        if (!sy && (keys & 1)) {
          sx = x + 5;
          sy = y - 6;
        }
        if (!(t & 1))
          ey++;
        if (!(t & 1)) {
          if (h < x)
            h++;
          else if (h > x)
            h--;
        }
        if (near(x, h, 10) && near(y, ey, 10))
          end = 1;
        if (sy && near(sx, h + 5, 7) && near(sy, ey + 3, 9)) {
          sy = 0;
          score++;
          ey = 18;
          h = 10 + (int)(seed >> 25);
        }
        if (ey > 127)
          end = 1;
      }
      if (sy)
        box(sx, sy, 2, 6, GOLD);
      foe(h, ey);
      draw(x, y, hero, 12, 12);
      box(x + 4, y + 12, 4, 1 + (t & 1), GOLD);
#elif GAME == 2
      if (started) {
        box(74 + 40 * lane, 116, 12, 12, -1);
        box(74 + 40 * op, cy, 12, 12, -1);
        if (press & 16 && lane < 2)
          lane++;
        if (press & 32 && lane > 0)
          lane--;
        cy += 1 + (score >= 4) + ((keys & 1) != 0);
        if (cy > 128) {
          cy = 17;
          score++;
          op = (seed >> 16) & 3;
          if (op == 3)
            op = 1;
        }
        if (lane == op && near(cy, 116, 11))
          end = 1;
        dash += 2;
        if (dash >= 16)
          dash = 0;
      }
      for (int a = 0; a < 2; a++)
        for (int b = 16; b < 141; b++)
          VRAM[b * 240 + 100 + a * 39] =
              ((b + dash) & 15) < 8 ? WHITE : RGB(10, 10, 15);
      x = 74 + 40 * op;
      box(x, cy, 12, 12, NAVY);
      box(x + 1, cy, 10, 12, MINT);
      box(x + 2, cy + 6, 8, 3, NAVY);
      box(x + 1, cy + 10, 3, 2, GOLD);
      box(x + 8, cy + 10, 3, 2, GOLD);
      draw(74 + 40 * lane, 116, hero, 12, 12);
#else
      if ((press & 32) && cursor > 0)
        cursor--;
      if ((press & 16) && cursor < 24)
        cursor++;
      if ((press & 64) && cursor >= 5)
        cursor -= 5;
      if ((press & 128) && cursor < 20)
        cursor += 5;
      if (press & 1) {
        toggle(&grid, cursor);
        score++;
      }
      if (!started || press)
        puzzle(grid, cursor);
      if (!grid)
        end = 2;
#endif
      if (GAME != 3 && score >= 8)
        end = 2;
      for (int i = 0; i < 8; i++)
        box(154 + i * 10, 6, 7, 4, i < score ? GOLD : RGB(10, 9, 18));
      if (!started || end) {
        box(73, 18, 94, 15, -1);
        draw(73, 18, labels + end * 1410, 94, 15);
      }
      if (!started)
        t = -1;
    }
  }
}
