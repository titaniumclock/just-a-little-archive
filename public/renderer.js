/**
 * 256x192 8-bit Famicom Pixel Art Renderer
 * Renders 6 distinct Bikini Bottom houses, rare Chocoholic Fan neighbor,
 * 3 underwater sky themes, chocolate sale celebration, and retro rhythm HUD.
 */

export const W = 256;
export const H = 192;

const SKY_THEMES = {
  day: {
    band1: '#238ec2',
    band2: '#2ea4d6',
    band3: '#45bde8',
    coral: '#277ea8',
    sand: '#e6cc6e',
    sandTop: '#f5e193',
    pebble: '#c4a64b',
    bubble: '#9be8ff',
    cloudColors: ['#f7a8b8', '#fff08a', '#9cf0c8'],
  },
  sunset: {
    band1: '#593b7a',
    band2: '#a8557a',
    band3: '#e88b5a',
    coral: '#6e3a59',
    sand: '#d49d57',
    sandTop: '#f2bd74',
    pebble: '#a36e34',
    bubble: '#ffd6a5',
    cloudColors: ['#ffd166', '#ff99c8', '#fcbf49'],
  },
  deep: {
    band1: '#0f172a',
    band2: '#1e1b4b',
    band3: '#312e81',
    coral: '#1e293b',
    sand: '#475569',
    sandTop: '#64748b',
    pebble: '#334155',
    bubble: '#a5f3fc',
    cloudColors: ['#6366f1', '#818cf8', '#38bdf8'],
  },
};

export function createRenderer(canvas, STATE) {
  const ctx = canvas && typeof canvas.getContext === 'function' ? canvas.getContext('2d') : null;
  if (!ctx) {
    return function renderNoop() {};
  }
  ctx.imageSmoothingEnabled = false;

  function px(x, y, w, h, color) {
    ctx.fillStyle = color;
    ctx.fillRect(Math.round(x), Math.round(y), Math.round(w), Math.round(h));
  }

  function drawFlowerCloud(cx, cy, color, skyCenter) {
    const x = Math.round(cx);
    const y = Math.round(cy);
    px(x - 3, y - 8, 6, 4, color);
    px(x - 3, y + 4, 6, 4, color);
    px(x - 8, y - 3, 4, 6, color);
    px(x + 4, y - 3, 4, 6, color);
    px(x - 6, y - 6, 3, 3, color);
    px(x + 3, y - 6, 3, 3, color);
    px(x - 6, y + 3, 3, 3, color);
    px(x + 3, y + 3, 3, 3, color);
    px(x - 3, y - 3, 6, 6, skyCenter);
    px(x - 1, y - 1, 2, 2, color);
  }

  function drawBackground(game, st) {
    const theme = SKY_THEMES[st.sky] || SKY_THEMES.day;

    px(0, 0, W, 56, theme.band1);
    px(0, 56, W, 40, theme.band2);
    px(0, 96, W, 34, theme.band3);

    if (game.lightningFlash > 0.05) {
      ctx.fillStyle = `rgba(224, 242, 254, ${(game.lightningFlash * 0.45).toFixed(2)})`;
      ctx.fillRect(0, 0, W, 130);
      if (game.lightningFlash > 0.5) {
        px(42, 18, 4, 26, '#f8fafc');
        px(38, 40, 4, 24, '#f8fafc');
        px(42, 60, 3, 22, '#bae6fd');
      }
    }

    if (st.sky === 'sunset') {
      px(34, 62, 26, 26, '#ffd166');
      px(38, 58, 18, 34, '#ffd166');
      px(30, 66, 34, 18, '#ffd166');
      px(38, 66, 18, 18, '#fff3b0');
    } else if (st.sky === 'deep') {
      px(34, 30, 16, 16, '#e2e8f0');
      px(38, 32, 12, 12, theme.band1);
    }

    game.clouds.forEach((c, idx) => {
      drawFlowerCloud(c.x, c.y, theme.cloudColors[idx % theme.cloudColors.length], theme.band1);
    });

    px(12, 114, 14, 16, theme.coral);
    px(16, 108, 6, 8, theme.coral);
    px(36, 118, 10, 12, theme.coral);
    px(126, 112, 16, 18, theme.coral);
    px(130, 106, 8, 8, theme.coral);

    for (const b of game.bubbles) {
      const bx = Math.round(b.x + Math.sin(game.time * 2 + b.phase) * 2);
      const by = Math.round(b.y);
      px(bx, by, b.r + 1, b.r + 1, theme.bubble);
      px(bx, by, 1, 1, '#ffffff');
    }

    px(0, 130, W, 62, theme.sand);
    px(0, 130, W, 3, theme.sandTop);
    const pebbles = [
      [16, 142], [44, 152], [118, 146], [136, 158], [24, 164],
      [72, 170], [228, 156], [244, 144], [148, 138],
    ];
    for (const [sx, sy] of pebbles) {
      px(sx, sy, 3, 2, theme.pebble);
    }

    px(96, 142, 18, 6, '#9eb0b8');
    px(97, 143, 16, 4, '#bdcdd4');
    px(120, 144, 22, 6, '#9eb0b8');
    px(121, 145, 20, 4, '#bdcdd4');
    px(146, 143, 20, 6, '#9eb0b8');
    px(147, 144, 18, 4, '#bdcdd4');
  }

  function drawNeighbor(game, cx, cy, nb) {
    const jitter =
      nb.accessory === 'chocoholic' ? Math.round(Math.sin(game.time * 32) * 1.5) : 0;
    const floatY =
      nb.accessory === 'ghost' ? Math.round(Math.sin(game.time * 5) * 3) : 0;
    const x = Math.round(cx) + jitter;
    const y = Math.round(cy) + floatY;

    if (nb.accessory === 'ghost') {
      px(x - 10, y + 6, 20, 20, nb.body);
      px(x - 10, y + 26, 6, 5, nb.body);
      px(x - 2, y + 26, 6, 6, nb.body);
      px(x + 6, y + 26, 4, 4, nb.body);
    } else if (nb.accessory === 'cyclops') {
      px(x - 6, y - 8, 12, 26, nb.body);
      px(x - 5, y - 10, 10, 4, nb.body);
      px(x + 3, y - 6, 3, 22, nb.shade);
      px(x - 5, y - 20, 2, 11, nb.fin);
      px(x + 3, y - 20, 2, 11, nb.fin);
      px(x - 7, y - 22, 2, 3, nb.fin);
      px(x + 5, y - 22, 2, 3, nb.fin);
    } else {
      px(x - 10, y + 6, 20, 26, nb.shirt);
      px(x - 10, y + 6, 20, 2, '#1e2436');
      if (nb.accessory === 'bowtie') {
        px(x - 5, y + 8, 4, 4, '#dc2626');
        px(x + 1, y + 8, 4, 4, '#dc2626');
        px(x - 1, y + 9, 2, 2, '#fef08a');
      } else if (nb.accessory === 'crab') {
        px(x - 10, y + 18, 20, 4, '#1e293b');
        px(x - 3, y + 18, 6, 4, '#facc15');
        px(x - 16, y + 8, 6, 8, '#dc2626');
        px(x - 15, y + 6, 4, 3, '#dc2626');
      } else if (nb.accessory === 'helmet') {
        px(x - 10, y + 6, 20, 3, '#94a3b8');
        px(x - 4, y + 12, 8, 5, '#38bdf8');
      }
    }

    if (nb.accessory !== 'cyclops') {
      px(x - 10, y - 16, 20, 22, nb.body);
      px(x - 8, y - 18, 16, 3, nb.body);
      px(x + 6, y - 14, 4, 18, nb.shade);
      if (nb.accessory !== 'ghost' && nb.accessory !== 'helmet') {
        px(x + 10, y - 12, 4, 10, nb.fin);
        px(x + 12, y - 10, 3, 6, nb.fin);
      }
    }

    if (nb.accessory === 'beret') {
      px(x - 12, y - 20, 24, 5, '#4c1d95');
      px(x - 2, y - 23, 4, 3, '#4c1d95');
    } else if (nb.accessory === 'sleepcap') {
      px(x - 10, y - 20, 20, 4, '#7aa7e6');
      px(x - 4, y - 23, 14, 4, '#7aa7e6');
      px(x + 10, y - 22, 4, 4, '#ffffff');
    } else if (nb.accessory === 'headband') {
      px(x - 10, y - 15, 20, 3, '#ef4444');
      px(x + 10, y - 15, 5, 2, '#ef4444');
      px(x + 11, y - 13, 4, 2, '#b91c1c');
      px(x - 16, y + 8, 3, 8, '#334155');
      px(x - 13, y + 11, 5, 2, '#94a3b8');
      px(x - 8, y + 8, 3, 8, '#334155');
    } else if (nb.accessory === 'crab') {
      px(x - 7, y - 23, 3, 7, '#dc2626');
      px(x + 2, y - 23, 3, 7, '#dc2626');
      if (game.neighborMood === 'bought') {
        px(x - 8, y - 24, 5, 5, '#fef08a');
        px(x + 1, y - 24, 5, 5, '#fef08a');
        px(x - 6, y - 23, 2, 3, '#111111');
        px(x + 3, y - 23, 2, 3, '#111111');
      } else {
        px(x - 8, y - 24, 5, 5, '#ffffff');
        px(x + 1, y - 24, 5, 5, '#ffffff');
        px(x - 6, y - 22, 2, 2, '#111111');
        px(x + 3, y - 22, 2, 2, '#111111');
      }
    } else if (nb.accessory === 'helmet') {
      px(x - 13, y - 20, 26, 2, '#e0f2fe');
      px(x - 13, y - 18, 2, 24, '#bae6fd');
      px(x + 11, y - 18, 2, 24, '#bae6fd');
      px(x - 11, y - 18, 3, 3, '#ffffff');
      px(x + 7, y - 22, 6, 6, '#f472b6');
      px(x + 9, y - 20, 2, 2, '#facc15');
    }

    // Holding bought chocolate bar!
    if (game.neighborMood === 'bought') {
      px(x - 18, y + 2, 10, 13, '#2b160c');
      px(x - 17, y + 3, 8, 5, '#6e3b1e');
      px(x - 17, y + 8, 8, 6, '#facc15');
    }

    // Eyes
    if (nb.accessory === 'crab') {
      if (game.neighborMood === 'blush' || game.neighborMood === 'bought') {
        px(x - 10, y - 6, 4, 2, '#ff7aa2');
        px(x + 2, y - 6, 4, 2, '#ff7aa2');
      } else if (game.neighborMood === 'horrified') {
        px(x + 6, y - 14, 2, 4, '#74d7ff');
      }
    } else if (nb.accessory === 'cyclops') {
      px(x - 4, y - 4, 8, 7, '#fef08a');
      px(x - 2, y - 2, 4, 4, '#dc2626');
      px(x - 1, y - 1, 2, 2, '#111111');
      px(x - 5, y - 6, 10, 2, '#111111');
    } else if (game.neighborMood === 'horrified') {
      px(x - 9, y - 12, 6, 7, '#ffffff');
      px(x - 2, y - 12, 6, 7, '#ffffff');
      px(x - 7, y - 9, 2, 2, '#111111');
      px(x, y - 9, 2, 2, '#111111');
      px(x + 6, y - 14, 2, 4, '#74d7ff');
    } else if (game.neighborMood === 'bought') {
      // Ecstatic starry/happy eyes!
      px(x - 8, y - 11, 6, 2, '#111111');
      px(x - 7, y - 13, 4, 2, '#111111');
      px(x - 1, y - 11, 6, 2, '#111111');
      px(x, y - 13, 4, 2, '#111111');
      px(x - 10, y - 5, 4, 2, '#ff5c8a');
      px(x + 2, y - 5, 4, 2, '#ff5c8a');
    } else if (game.neighborMood === 'blush') {
      px(x - 8, y - 11, 5, 5, '#ffffff');
      px(x - 1, y - 11, 5, 5, '#ffffff');
      px(x - 7, y - 9, 2, 2, '#111111');
      px(x, y - 9, 2, 2, '#111111');
      px(x - 10, y - 5, 4, 2, '#ff7aa2');
      px(x + 2, y - 5, 4, 2, '#ff7aa2');
    } else if (game.neighborMood === 'excited' || nb.accessory === 'chocoholic') {
      px(x - 9, y - 12, 6, 6, '#ffffff');
      px(x - 2, y - 12, 6, 6, '#ffffff');
      px(x - 8, y - 10, 3, 3, '#111111');
      px(x - 1, y - 10, 3, 3, '#111111');
      px(x - 8, y - 11, 1, 1, '#fef08a');
      px(x - 1, y - 11, 1, 1, '#fef08a');
    } else if (nb.accessory === 'ghost') {
      px(x - 8, y - 11, 5, 5, '#fef08a');
      px(x - 1, y - 11, 5, 5, '#fef08a');
      px(x - 7, y - 9, 2, 2, '#14532d');
      px(x, y - 9, 2, 2, '#14532d');
    } else {
      px(x - 8, y - 11, 5, 5, '#ffffff');
      px(x - 1, y - 11, 5, 5, '#ffffff');
      px(x - 8, y - 11, 5, 2, nb.shade);
      px(x - 1, y - 11, 5, 2, nb.shade);
      px(x - 7, y - 8, 2, 2, '#111111');
      px(x, y - 8, 2, 2, '#111111');
    }

    // Mouth
    if (nb.accessory === 'cyclops') {
      px(x - 4, y + 6, 8, 3, '#14532d');
      px(x - 3, y + 7, 6, 1, '#ffffff');
    } else if (game.neighborMood === 'horrified' || nb.accessory === 'chocoholic') {
      px(x - 9, y - 3, 8, 5, '#2b121c');
      px(x - 8, y - 2, 6, 2, '#ffffff');
    } else if (game.neighborMood === 'bought' || game.neighborMood === 'excited') {
      px(x - 9, y - 3, 8, 4, '#2b121c');
      px(x - 8, y - 1, 6, 2, '#ff85a2');
    } else if (game.neighborMood === 'blush') {
      px(x - 7, y - 2, 5, 2, '#2b121c');
    } else {
      px(x - 10, y - 2, 8, 2, '#2b121c');
    }
  }

  function drawHouseShell(style) {
    if (style === 'submarine') {
      px(154, 28, 102, 118, '#6c8094');
      px(160, 22, 96, 8, '#6c8094');
      px(154, 28, 4, 118, '#a4b7c9');
      px(154, 142, 102, 4, '#485869');
      px(222, 10, 14, 14, '#485869');
      px(220, 8, 18, 4, '#6c8094');
      for (let ry = 36; ry <= 134; ry += 16) px(159, ry, 2, 2, '#485869');
      px(228, 52, 18, 18, '#485869');
      px(230, 54, 14, 14, '#5ec8e8');
      px(232, 56, 4, 4, '#c7f4ff');
      return { door: '#8c9fb0', doorDark: '#485869', accent: '#f2c94c', porthole: true };
    }

    if (style === 'moai') {
      px(156, 18, 92, 128, '#536275');
      px(164, 12, 76, 8, '#64748b');
      px(156, 18, 5, 128, '#7d8fa6');
      px(152, 28, 98, 9, '#3d4959');
      px(154, 26, 94, 4, '#7d8fa6');
      px(166, 39, 14, 12, '#1e293b');
      px(168, 41, 10, 8, '#fbbf24');
      px(226, 39, 14, 12, '#1e293b');
      px(228, 41, 10, 8, '#fbbf24');
      px(222, 50, 12, 34, '#64748b');
      px(220, 76, 16, 10, '#3d4959');
      px(246, 52, 8, 32, '#3d4959');
      return { door: '#7c5333', doorDark: '#4a2f1a', accent: '#d97706', porthole: false };
    }

    if (style === 'pineapple') {
      px(174, 12, 54, 10, '#22c55e');
      px(184, 6, 34, 8, '#16a34a');
      px(164, 16, 16, 8, '#15803d');
      px(222, 16, 18, 8, '#15803d');
      px(196, 2, 10, 8, '#4ade80');
      px(156, 24, 92, 122, '#f59e0b');
      px(162, 20, 80, 6, '#fbbf24');
      px(156, 24, 4, 122, '#fcd34d');
      for (let y = 30; y < 140; y += 14) {
        for (let x = 160; x < 244; x += 14) {
          px(x, y, 4, 2, '#b45309');
          px(x + 6, y + 6, 4, 2, '#d97706');
        }
      }
      px(226, 48, 18, 18, '#64748b');
      px(228, 50, 14, 14, '#38bdf8');
      px(230, 52, 4, 4, '#e0f2fe');
      return { door: '#64748b', doorDark: '#334155', accent: '#94a3b8', porthole: true };
    }

    if (style === 'shell') {
      px(152, 46, 104, 100, '#f472b6');
      px(160, 32, 88, 16, '#f9a8d4');
      px(172, 22, 64, 12, '#fbcfe8');
      for (let rx = 162; rx <= 246; rx += 16) px(rx, 32, 3, 112, '#db2777');
      for (let pxX = 164; pxX <= 222; pxX += 8) px(pxX, 46, 4, 4, '#fffbeb');
      px(228, 58, 16, 20, '#9d174d');
      px(230, 60, 12, 16, '#fde68a');
      return { door: '#c084fc', doorDark: '#7e22ce', accent: '#fef08a', porthole: false };
    }

    if (style === 'anchor') {
      px(184, 6, 36, 18, '#1e293b');
      px(192, 10, 20, 10, '#a8557a');
      px(160, 24, 86, 10, '#334155');
      px(154, 34, 100, 112, '#1e3a5f');
      px(154, 34, 5, 112, '#475569');
      for (let cy = 38; cy <= 130; cy += 12) {
        px(236, cy, 8, 8, '#94a3b8');
        px(238, cy + 2, 4, 4, '#1e3a5f');
      }
      for (let ry = 40; ry <= 136; ry += 16) px(160, ry, 3, 3, '#94a3b8');
      return { door: '#475569', doorDark: '#0f172a', accent: '#f59e0b', porthole: true };
    }

    if (style === 'chocohouse') {
      // Special Rare Chocoholic Fan's golden-brown tiled house!
      px(154, 28, 100, 118, '#78350f');
      px(160, 20, 88, 10, '#92400e');
      px(154, 28, 4, 118, '#b45309');
      // Chocolate bar brick grid
      for (let y = 34; y < 140; y += 14) {
        for (let x = 160; x < 248; x += 18) {
          px(x, y, 14, 10, '#92400e');
          px(x + 2, y + 2, 10, 6, '#78350f');
        }
      }
      // Golden heart emblem above door
      px(188, 34, 10, 10, '#facc15');
      return { door: '#d97706', doorDark: '#78350f', accent: '#fef08a', porthole: false };
    }

    if (style === 'crab_trap') {
      px(154, 34, 102, 112, '#8c4f24');
      px(160, 26, 94, 10, '#a35d2c');
      px(168, 20, 80, 8, '#b36a35');
      px(154, 34, 4, 112, '#c27a44');
      for (let py = 38; py < 144; py += 12) px(154, py, 102, 2, '#5c3114');
      for (let rx = 160; rx <= 246; rx += 22) px(rx, 26, 3, 120, '#5c3114');
      // Nautical pennant flags along the eaves
      const flags = ['#ef4444', '#facc15', '#38bdf8', '#22c55e', '#f97316'];
      for (let i = 0; i < flags.length; i++) {
        px(164 + i * 16, 24, 10, 6, flags[i]);
        px(166 + i * 16, 30, 6, 3, flags[i]);
      }
      px(226, 54, 20, 20, '#3b2313');
      px(228, 56, 16, 16, '#fde68a');
      px(235, 56, 2, 16, '#3b2313');
      px(228, 63, 16, 2, '#3b2313');
      return { door: '#9a5b2c', doorDark: '#52290f', accent: '#facc15', porthole: true };
    }

    if (style === 'treedome') {
      // Translucent glass dome + oak tree visible inside
      px(162, 22, 92, 124, '#bae6fd');
      px(174, 14, 72, 10, '#bae6fd');
      px(188, 10, 44, 6, '#e0f2fe');
      px(164, 24, 4, 120, '#ecfeff');
      // Interior tree canopy & grass floor
      px(224, 90, 12, 46, '#7c4d2b');
      px(214, 44, 34, 48, '#22c55e');
      px(220, 34, 24, 16, '#16a34a');
      px(210, 56, 40, 26, '#4ade80');
      px(162, 134, 92, 12, '#16a34a');
      // Steel dome frame & airlock vestibule
      px(154, 46, 70, 100, '#94a3b8');
      px(158, 42, 62, 6, '#cbd5e1');
      px(154, 46, 4, 100, '#e2e8f0');
      px(160, 48, 58, 4, '#facc15');
      return { door: '#cbd5e1', doorDark: '#475569', accent: '#f59e0b', porthole: true };
    }

    if (style === 'bucket') {
      // Giant riveted metal bucket with handle fist silhouette
      px(154, 30, 102, 116, '#334155');
      px(150, 24, 106, 8, '#1e293b');
      px(154, 30, 5, 116, '#64748b');
      px(154, 52, 102, 3, '#0f172a');
      px(154, 128, 102, 4, '#0f172a');
      for (let ry = 36; ry <= 140; ry += 16) px(160, ry, 2, 2, '#94a3b8');
      // Fist emblem on roof
      px(208, 6, 26, 18, '#475569');
      px(206, 10, 30, 10, '#64748b');
      px(214, 6, 2, 10, '#1e293b');
      px(220, 6, 2, 10, '#1e293b');
      px(226, 6, 2, 10, '#1e293b');
      // Red laboratory window
      px(228, 58, 18, 22, '#0f172a');
      px(230, 60, 14, 18, '#dc2626');
      px(232, 62, 4, 6, '#fca5a5');
      return { door: '#475569', doorDark: '#0f172a', accent: '#ef4444', porthole: true };
    }

    // 'shipwreck'
    px(156, 30, 98, 116, '#5c3a21');
    for (let py = 36; py < 144; py += 12) px(156, py, 98, 2, '#3b2313');
    px(152, 24, 104, 8, '#3b2313');
    px(228, 6, 4, 22, '#784c2b');
    px(232, 8, 18, 10, '#0f172a');
    px(238, 10, 5, 5, '#e2e8f0');
    px(226, 54, 18, 18, '#29170b');
    px(228, 56, 14, 14, '#a3e635');
    px(234, 56, 2, 14, '#29170b');
    px(228, 62, 14, 2, '#29170b');
    return { door: '#7c4d2b', doorDark: '#3b2313', accent: '#a3e635', porthole: false };
  }

  function drawHouse(game, st) {
    const doorPalette = drawHouseShell(st.houseStyle);

    const dx = 168;
    const dy = 56;
    const dw = 48;
    const dh = 88;
    px(dx - 3, dy - 3, dw + 6, dh + 3, '#1e293b');
    px(dx - 1, dy - 1, dw + 2, dh + 1, doorPalette.doorDark);
    px(dx, dy, dw, dh, '#14192b');
    px(dx, dy + dh - 6, dw, 6, '#232b45');

    if (game.doorOpen > 0.12) {
      ctx.save();
      ctx.beginPath();
      ctx.rect(dx, dy, dw, dh);
      ctx.clip();
      const peekOffset = (1 - game.doorOpen) * 14;
      drawNeighbor(game, dx + 24 + peekOffset, dy + 42, st.neighbor);
      ctx.restore();
    }

    const panelW = Math.max(5, Math.round(dw * (1 - game.doorOpen * 0.86)));
    const panelX = dx + dw - panelW;
    px(panelX, dy, panelW, dh, doorPalette.door);
    px(panelX, dy, 2, dh, 'rgba(255,255,255,0.28)');
    px(panelX + panelW - 2, dy, 2, dh, doorPalette.doorDark);

    if (panelW > 20) {
      if (doorPalette.porthole) {
        const portholeX = panelX + Math.round(panelW * 0.32);
        px(portholeX, dy + 14, Math.min(14, panelW - 10), 14, doorPalette.doorDark);
        if (panelW > 26) {
          px(portholeX + 2, dy + 16, 10, 10, '#3a536b');
          px(portholeX + 4, dy + 18, 3, 3, '#9ad9f2');
        }
      } else {
        px(panelX + 8, dy + 10, Math.max(4, panelW - 16), 28, doorPalette.doorDark);
        px(panelX + 10, dy + 12, Math.max(2, panelW - 20), 24, doorPalette.door);
      }
      px(panelX + 5, dy + 46, 5, 5, doorPalette.accent);
      px(panelX + 6, dy + 47, 2, 2, '#ffffff');
    }

    if (st.prop === 'zzz' && panelW > 28) {
      px(panelX + 14, dy + 32, 18, 10, '#fef08a');
      px(panelX + 16, dy + 35, 14, 2, '#713f12');
      px(panelX + 18, dy + 38, 10, 2, '#713f12');
    }

    if (game.state === STATE.SLAMMED && game.stateTime < 0.22) {
      px(dx - 8, dy + 12, 6, 2, '#ffffff');
      px(dx - 11, dy + 34, 8, 2, '#ffe066');
      px(dx - 7, dy + 62, 6, 2, '#ffffff');
    }
  }

  function drawPatrick(game) {
    let bx = 88;
    let by = 144;

    let bob =
      game.state === STATE.IDLE_DOOR || game.state === STATE.TITLE
        ? Math.round(Math.sin(game.time * 3.5) * 1)
        : 0;
    if (game.state === STATE.SOLD) {
      // Ecstatic victory jump!
      bob = -Math.abs(Math.round(Math.sin(game.time * 9) * 8));
    }
    if (game.state === STATE.SINGING) {
      bx += 8;
    } else if (game.state === STATE.KNOCKING) {
      bx += 26;
    } else if (game.state === STATE.SLAMMED && game.stateTime < 0.18) {
      bx -= 6;
    }

    const lean = game.state === STATE.SINGING ? Math.round(Math.sin(game.time * 10) * 1) : 0;
    const x = bx + lean;
    const y = by + bob;

    const PINK = '#ff85a2';
    const PINK_DARK = '#d95b7b';
    const PINK_LIGHT = '#ffb3c6';
    const OUTLINE = '#331420';
    const SHORTS = '#8ce038';
    const SHORTS_DARK = '#62ad1f';
    const FLOWER = '#9333ea';

    px(x - 20, by - 1, 40, 4, 'rgba(60,40,20,0.28)');

    px(x - 14, y - 10, 9, 10, OUTLINE);
    px(x - 13, y - 9, 7, 8, PINK);
    px(x + 5, y - 10, 9, 10, OUTLINE);
    px(x + 6, y - 9, 7, 8, PINK);

    px(x - 20, y - 24, 40, 16, OUTLINE);
    px(x - 19, y - 23, 38, 14, SHORTS);
    px(x - 19, y - 12, 38, 3, SHORTS_DARK);
    px(x - 2, y - 14, 4, 6, OUTLINE);
    px(x - 14, y - 20, 4, 4, FLOWER);
    px(x - 13, y - 19, 2, 2, '#c084fc');
    px(x + 4, y - 18, 5, 4, FLOWER);
    px(x + 5, y - 17, 2, 2, '#c084fc');
    px(x - 4, y - 22, 4, 3, FLOWER);

    const layers = [
      { dy: -34, w: 38 },
      { dy: -44, w: 34 },
      { dy: -52, w: 28 },
      { dy: -59, w: 22 },
      { dy: -65, w: 16 },
      { dy: -70, w: 10 },
      { dy: -74, w: 6 },
    ];
    for (const l of layers) px(x - l.w / 2 - 1, y + l.dy - 1, l.w + 2, 11, OUTLINE);
    for (const l of layers) {
      px(x - l.w / 2, y + l.dy, l.w, 10, PINK);
      px(x - l.w / 2, y + l.dy, 3, 10, PINK_LIGHT);
      px(x + l.w / 2 - 3, y + l.dy, 3, 10, PINK_DARK);
    }

    px(x, y - 28, 2, 2, PINK_DARK);

    // Arms
    if (game.state === STATE.SOLD) {
      // Arms raised in triumph holding a big gold coin!
      px(x - 26, y - 50, 9, 14, OUTLINE);
      px(x - 25, y - 49, 7, 12, PINK);
      px(x + 17, y - 50, 9, 14, OUTLINE);
      px(x + 18, y - 49, 7, 12, PINK);
      // Shiny gold coin in hand
      px(x + 18, y - 60, 10, 10, '#b45309');
      px(x + 19, y - 59, 8, 8, '#facc15');
      px(x + 21, y - 57, 2, 4, '#fef9c3');
    } else if (game.state === STATE.SINGING || game.state === STATE.REACTION) {
      px(x - 30, y - 40, 14, 8, OUTLINE);
      px(x - 29, y - 39, 13, 6, PINK);
      const wave = Math.round(Math.sin(game.time * 12) * 2);
      px(x + 15, y - 44 + wave, 17, 8, OUTLINE);
      px(x + 15, y - 43 + wave, 16, 6, PINK);
      px(x + 28, y - 50 + wave, 8, 12, '#2b160c');
      px(x + 29, y - 49 + wave, 6, 5, '#6e3b1e');
      px(x + 29, y - 44 + wave, 6, 5, '#e6c24c');
    } else if (game.state === STATE.KNOCKING) {
      px(x - 26, y - 38, 10, 9, OUTLINE);
      px(x - 25, y - 37, 9, 7, PINK);
      px(x - 32, y - 45, 10, 14, '#2b160c');
      px(x - 31, y - 44, 8, 6, '#6e3b1e');
      px(x - 31, y - 38, 8, 6, '#e6c24c');
      const ext = game.stateTime % 0.22 < 0.1 ? 6 : 0;
      px(x + 15, y - 42, 16 + ext, 8, OUTLINE);
      px(x + 15, y - 41, 15 + ext, 6, PINK);
    } else {
      px(x - 26, y - 38, 10, 9, OUTLINE);
      px(x - 25, y - 37, 9, 7, PINK);
      px(x - 32, y - 45, 10, 14, '#2b160c');
      px(x - 31, y - 44, 8, 6, '#6e3b1e');
      px(x - 31, y - 38, 8, 6, '#e6c24c');
      px(x - 29, y - 42, 2, 2, '#995730');
      px(x + 15, y - 36, 9, 9, OUTLINE);
      px(x + 15, y - 35, 8, 7, PINK);
    }

    // Eyebrows
    if (game.patrickMood === 'perfect' || game.patrickMood === 'sing' || game.patrickMood === 'happy') {
      px(x - 8, y - 57, 6, 2, OUTLINE);
      px(x + 2, y - 57, 6, 2, OUTLINE);
      px(x - 9, y - 56, 2, 2, OUTLINE);
      px(x + 7, y - 56, 2, 2, OUTLINE);
    } else {
      px(x - 8, y - 56, 6, 2, OUTLINE);
      px(x + 2, y - 56, 6, 2, OUTLINE);
    }

    // Eyes
    if (game.patrickMood === 'perfect' || game.patrickMood === 'happy') {
      px(x - 7, y - 50, 6, 2, OUTLINE);
      px(x - 6, y - 52, 4, 2, OUTLINE);
      px(x + 1, y - 50, 6, 2, OUTLINE);
      px(x + 2, y - 52, 4, 2, OUTLINE);
      px(x - 11, y - 46, 4, 2, '#ff4d79');
      px(x + 7, y - 46, 4, 2, '#ff4d79');
    } else if (game.patrickMood === 'crack') {
      px(x - 7, y - 52, 5, 2, OUTLINE);
      px(x - 5, y - 50, 4, 2, OUTLINE);
      px(x + 2, y - 52, 5, 2, OUTLINE);
      px(x + 1, y - 50, 4, 2, OUTLINE);
    } else if (game.patrickMood === 'stunned') {
      px(x - 7, y - 53, 6, 8, OUTLINE);
      px(x - 6, y - 52, 4, 6, '#ffffff');
      px(x + 1, y - 53, 6, 8, OUTLINE);
      px(x + 2, y - 52, 4, 6, '#ffffff');
      px(x - 4, y - 50, 2, 2, '#111111');
      px(x + 4, y - 50, 2, 2, '#111111');
    } else {
      px(x - 7, y - 53, 6, 8, OUTLINE);
      px(x - 6, y - 52, 4, 6, '#ffffff');
      px(x + 1, y - 53, 6, 8, OUTLINE);
      px(x + 2, y - 52, 4, 6, '#ffffff');
      px(x - 4, y - 50, 2, 3, '#111111');
      px(x + 4, y - 50, 2, 3, '#111111');
    }

    // Mouth
    if (game.state === STATE.SOLD) {
      px(x - 6, y - 43, 12, 6, OUTLINE);
      px(x - 5, y - 42, 10, 4, '#8f1d38');
      px(x - 3, y - 40, 6, 2, '#ff6b8b');
    } else if (game.state === STATE.SINGING && game.patrickMouth > 0.08) {
      const mh = Math.max(4, Math.round(9 * game.patrickMouth));
      const mw = game.patrickMood === 'crack' ? 12 : 9;
      px(x - mw / 2, y - 43, mw, mh, OUTLINE);
      px(x - mw / 2 + 1, y - 42, mw - 2, Math.max(2, mh - 2), '#8f1d38');
      if (mh >= 6) px(x - 2, y - 43 + mh - 3, 4, 2, '#ff6b8b');
    } else if (game.patrickMood === 'stunned') {
      px(x - 3, y - 41, 6, 2, OUTLINE);
    } else if (game.state === STATE.SINGING) {
      px(x - 3, y - 42, 6, 4, OUTLINE);
      px(x - 2, y - 41, 4, 2, '#8f1d38');
    } else {
      px(x - 5, y - 42, 10, 2, OUTLINE);
      px(x - 6, y - 43, 2, 2, OUTLINE);
      px(x + 4, y - 43, 2, 2, OUTLINE);
    }
  }

  function drawSpeechBubble(x, y, text, alignRight, bgColor) {
    ctx.font = 'bold 10px monospace';
    const metrics = ctx.measureText(text);
    const bw = Math.max(38, Math.ceil(metrics.width) + 12);
    const bh = 18;
    const rawBx = alignRight ? Math.round(x - bw) : Math.round(x);
    const bx = Math.max(4, Math.min(W - bw - 4, rawBx));
    const by = Math.round(y - bh);

    px(bx - 1, by - 1, bw + 2, bh + 2, '#111827');
    px(bx, by, bw, bh, bgColor || '#ffffff');
    const tx = alignRight ? bx + bw - 10 : bx + 8;
    px(tx, by + bh, 4, 3, '#111827');
    px(tx + 1, by + bh, 2, 2, bgColor || '#ffffff');

    ctx.fillStyle = '#111827';
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.fillText(text, bx + bw / 2, by + bh / 2 + 0.5);
  }

  function drawParticles(game) {
    for (const p of game.particles) {
      const x = Math.round(p.x);
      const y = Math.round(p.y);
      if (p.type === 'heart') {
        px(x - 3, y - 2, 2, 2, p.color);
        px(x + 1, y - 2, 2, 2, p.color);
        px(x - 3, y, 6, 2, p.color);
        px(x - 2, y + 2, 4, 1, p.color);
        px(x - 1, y + 3, 2, 1, p.color);
      } else if (p.type === 'coin') {
        px(x - 3, y - 3, 6, 6, '#b45309');
        px(x - 2, y - 2, 4, 4, '#facc15');
        px(x - 1, y - 2, 1, 3, '#fef9c3');
      } else if (p.type === 'note') {
        px(x, y - 5, 2, 6, p.color);
        px(x + 2, y - 5, 3, 2, p.color);
        px(x - 2, y, 4, 3, p.color);
      } else if (p.type === 'crack') {
        px(x - 2, y - 3, 2, 2, p.color);
        px(x, y - 1, 2, 2, p.color);
        px(x - 2, y + 1, 2, 2, p.color);
        px(x + 2, y - 3, 2, 6, '#ffe066');
      } else if (p.type === 'dust') {
        const s = Math.max(2, Math.round((p.life / p.maxLife) * 6));
        px(x, y, s, s, p.color);
      } else if (p.type === 'sweat') {
        px(x, y, 2, 4, p.color);
        px(x - 1, y + 2, 4, 2, p.color);
      } else if (p.type === 'text') {
        ctx.font = 'bold 10px monospace';
        ctx.textAlign = 'center';
        ctx.textBaseline = 'middle';
        ctx.fillStyle = '#111827';
        ctx.fillText(p.text, x + 1, y + 1);
        ctx.fillStyle = p.color;
        ctx.fillText(p.text, x, y);
      }
    }
  }

  function drawHudBar(game, st) {
    px(0, 0, W, 16, '#111827');
    px(0, 16, W, 2, '#334155');

    ctx.font = 'bold 9px monospace';
    ctx.textBaseline = 'middle';
    ctx.textAlign = 'left';
    ctx.fillStyle = '#ffe066';
    const progressTxt =
      game.mode === 'tour'
        ? `TOUR ${game.houseNum}/6`
        : `#${String(game.houseNum).padStart(2, '0')}`;
    ctx.fillText(`${progressTxt} ${st.houseLabel}`, 6, 8.5);

    ctx.textAlign = 'right';
    ctx.fillStyle = '#7cf29c';
    ctx.fillText(`SCORE ${game.score}  🍫${game.chocolatesSold}`, W - 6, 8.5);
  }

  function drawRhythmTrack(game) {
    const tx = 14;
    const ty = 150;
    const tw = W - 28;
    const th = 34;

    px(tx - 2, ty - 2, tw + 4, th + 4, '#ffffff');
    px(tx - 1, ty - 1, tw + 2, th + 2, '#111827');
    px(tx, ty, tw, th, '#182238');

    const railX = tx + 10;
    const railW = tw - 20;
    const railY = ty + 18;
    px(railX, railY - 1, railW, 3, '#334155');

    for (let b = 0; b <= 1; b++) {
      const bx = railX + Math.round(((b * game.beatSec) / game.songDuration) * railW);
      px(bx, railY - 4, 2, 9, '#475569');
    }

    for (const n of game.notes) {
      const nx = railX + Math.round((n.time / game.songDuration) * railW);
      let boxCol = '#3b82f6';
      let borderCol = '#93c5fd';
      if (n.state === 'perfect') {
        boxCol = '#eab308';
        borderCol = '#fef08a';
      } else if (n.state === 'good') {
        boxCol = '#16a34a';
        borderCol = '#bbf7d0';
      } else if (n.state === 'off' || n.state === 'miss') {
        boxCol = '#dc2626';
        borderCol = '#fecaca';
      }

      px(nx - 11, ty + 6, 22, 22, borderCol);
      px(nx - 10, ty + 7, 20, 20, boxCol);

      ctx.font = 'bold 10px monospace';
      ctx.textAlign = 'center';
      ctx.textBaseline = 'middle';
      ctx.fillStyle = '#ffffff';
      ctx.fillText(n.char, nx, ty + 17.5);
    }

    const progress = Math.min(1, Math.max(0, game.songTime / game.songDuration));
    const cx = railX + Math.round(progress * railW);
    px(cx - 2, ty + 3, 4, th - 6, '#ffe066');
    px(cx - 1, ty + 2, 2, th - 4, '#ffffff');

    if (game.songTime < game.beatSec * 1.65) {
      ctx.font = 'bold 9px monospace';
      ctx.textAlign = 'left';
      ctx.textBaseline = 'middle';
      ctx.fillStyle = '#fef08a';
      const countTxt = game.songTime < game.beatSec ? '준비...' : '하나!';
      ctx.fillText(countTxt, tx + 6, ty - 7);
    }
  }

  function drawResultBanner(game) {
    const bx = 20;
    const by = 152;
    const bw = W - 40;
    const bh = 30;
    px(bx - 2, by - 2, bw + 4, bh + 4, '#ffffff');
    px(bx - 1, by - 1, bw + 2, bh + 2, '#111827');
    px(bx, by, bw, bh, '#182238');

    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';

    let title = '진심 어린 열창! (문 쾅!)';
    let color = '#7cf29c';
    if (game.state === STATE.SOLD) {
      title = `★ 초콜릿 판매 성공! (+${game.lastRoundScore}점) ★`;
      color = '#ffe066';
    } else if (game.outcome === 'perfect') {
      title = `★ 완벽 열창! (+${game.lastRoundScore}점 · 근데 쾅!) ★`;
      color = '#ffe066';
    } else if (game.outcome === 'disaster') {
      title = `대참사 삑사리! (+${game.lastRoundScore}점 · 초고속 쾅!)`;
      color = '#ff8787';
    } else {
      title = `진심 어린 열창! (+${game.lastRoundScore}점 · 문 쾅!)`;
    }

    ctx.font = 'bold 9px monospace';
    ctx.fillStyle = color;
    ctx.fillText(title, W / 2, by + 10);

    if (game.stateTime >= 0.45 && Math.floor(game.time * 3) % 2 === 0) {
      const nextLabel =
        game.mode === 'tour' && game.houseNum >= 6
          ? '▶ SPACE / 클릭으로 투어 결과 보기'
          : '▶ SPACE / 클릭으로 다음 집 가기';
      ctx.font = 'bold 9px monospace';
      ctx.fillStyle = '#e2e8f0';
      ctx.fillText(nextLabel, W / 2, by + 22);
    }
  }

  function drawTourCompleteOverlay(game) {
    const bx = 22;
    const by = 28;
    const bw = W - 44;
    const bh = 114;
    px(bx - 2, by - 2, bw + 4, bh + 4, '#ffe066');
    px(bx - 1, by - 1, bw + 2, bh + 2, '#111827');
    px(bx, by, bw, bh, '#131c33');

    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.font = 'bold 13px monospace';
    ctx.fillStyle = '#ffe066';
    ctx.fillText('★ 6집 투어 완료! ★', W / 2, by + 18);

    const summary = game.tourSummary || {
      score: game.score,
      chocolatesSold: game.chocolatesSold,
      slammedCount: game.slammedCount,
      perfectHouses: game.perfectRounds,
      grade: 'C',
    };

    ctx.font = 'bold 11px monospace';
    ctx.fillStyle = '#7cf29c';
    ctx.fillText(`총점 ${summary.score}점 · 등급 ${summary.grade}`, W / 2, by + 42);

    ctx.font = 'bold 9px monospace';
    ctx.fillStyle = '#e2e8f0';
    ctx.fillText(
      `초콜릿 판매 ${summary.chocolatesSold}개 · 문전박대 ${summary.slammedCount}회`,
      W / 2,
      by + 64
    );
    ctx.fillText(`완벽 열창 ${summary.perfectHouses}집 · 최고 연속 ${summary.maxStreak || 0}`, W / 2, by + 80);

    ctx.fillStyle = '#ff85a2';
    ctx.fillText('아래에서 온라인 랭킹을 등록하세요!', W / 2, by + 100);
  }

  function drawTitleOverlay(game) {
    const bx = 24;
    const by = 24;
    const bw = W - 48;
    const bh = 54;

    px(bx - 2, by - 2, bw + 4, bh + 4, '#ffffff');
    px(bx - 1, by - 1, bw + 2, bh + 2, '#111827');
    px(bx, by, bw, bh, '#1e1b4b');

    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.font = 'bold 16px monospace';
    ctx.fillStyle = '#111827';
    ctx.fillText('사랑해요~ ★', W / 2 + 1, by + 20);
    ctx.fillStyle = '#ff85a2';
    ctx.fillText('사랑해요~ ★', W / 2, by + 19);

    ctx.font = 'bold 9px monospace';
    ctx.fillStyle = '#ffe066';
    const sub =
      game.mode === 'tour'
        ? '6집 투어 랭킹전 · 초콜릿 판매 도전!'
        : '자유 방문 모드 · 끝없는 비키니시티 열창';
    ctx.fillText(sub, W / 2, by + 40);

    if (Math.floor(game.time * 2.6) % 2 === 0) {
      px(52, 160, W - 104, 18, '#111827');
      ctx.font = 'bold 10px monospace';
      ctx.fillStyle = '#ffffff';
      ctx.fillText('▶ PRESS SPACE / CLICK', W / 2, 169.5);
    }
  }

  function drawScanlines(game) {
    if (!game.crtEnabled) return;
    ctx.fillStyle = 'rgba(0, 0, 0, 0.14)';
    for (let y = 0; y < H; y += 2) ctx.fillRect(0, y, W, 1);
  }

  return function render(game, st) {
    ctx.save();

    if (game.shakeTime > 0) {
      const sx = Math.round((Math.random() - 0.5) * 2 * game.shakeMag);
      const sy = Math.round((Math.random() - 0.5) * 2 * game.shakeMag);
      ctx.translate(sx, sy);
    }

    drawBackground(game, st);
    drawHouse(game, st);
    drawPatrick(game);
    drawParticles(game);

    if (game.state === STATE.IDLE_DOOR) {
      if (Math.floor(game.time * 2.0) % 2 === 0) {
        drawSpeechBubble(44, 62, st.lines.idle, false, '#fffbeb');
      }
    } else if (game.state === STATE.DOOR_OPENING && game.doorOpen > 0.65) {
      drawSpeechBubble(242, 54, st.lines.greeting, true, '#ffffff');
    } else if (game.state === STATE.SINGING) {
      if (game.sungPhrase) {
        drawSpeechBubble(30, 64, `${game.sungPhrase}♪`, false, '#fff0f6');
      } else {
        drawSpeechBubble(242, 54, st.lines.greeting, true, '#ffffff');
      }
      if (game.lastJudgeTimer > 0 && game.lastJudgeText) {
        ctx.font = 'bold 11px monospace';
        ctx.textAlign = 'center';
        ctx.textBaseline = 'middle';
        ctx.fillStyle = '#111827';
        ctx.fillText(game.lastJudgeText, 97, 141);
        ctx.fillStyle = game.lastJudgeColor;
        ctx.fillText(game.lastJudgeText, 96, 140);
      }
    } else if (game.state === STATE.REACTION) {
      if (game.pendingSale) {
        drawSpeechBubble(246, 54, st.lines.buy || '초콜릿 전부 주시오!!', true, '#fef9c3');
      } else if (game.outcome === 'perfect') {
        const line = game.stateTime < 0.60 ? st.lines.perfect1 : st.lines.perfect2;
        drawSpeechBubble(246, 54, line, true, '#fff0f6');
      } else if (game.outcome === 'disaster') {
        drawSpeechBubble(246, 54, st.lines.off, true, '#ffe3e3');
      } else {
        drawSpeechBubble(242, 54, st.lines.good, true, '#ffffff');
      }
    } else if (game.state === STATE.SOLD) {
      drawSpeechBubble(246, 54, st.lines.buyAfter || '정말 감동이야! 🍫', true, '#fef9c3');
      drawSpeechBubble(34, 62, '야호!! 팔았다!!', false, '#dcfce7');
    } else if (game.state === STATE.SLAMMED) {
      if (game.stateTime < 0.55) {
        ctx.font = 'bold 18px monospace';
        ctx.textAlign = 'center';
        ctx.textBaseline = 'middle';
        const slamText =
          st.houseStyle === 'anchor' || st.houseStyle === 'bucket' ? '콰아앙!!' : '쾅!!';
        ctx.fillStyle = '#111827';
        ctx.fillText(slamText, 165, 91);
        ctx.fillStyle = '#ffe066';
        ctx.fillText(slamText, 164, 90);
      } else {
        drawSpeechBubble(34, 66, st.lines.after, false, '#ffffff');
      }
    }

    if (game.state === STATE.TITLE) {
      drawTitleOverlay(game);
    } else {
      drawHudBar(game, st);
      if (game.state === STATE.SINGING) {
        drawRhythmTrack(game);
      } else if (game.state === STATE.SLAMMED || game.state === STATE.SOLD) {
        drawResultBanner(game);
      } else if (game.state === STATE.TOUR_COMPLETE) {
        drawTourCompleteOverlay(game);
      }
    }

    ctx.restore();
    drawScanlines(game);
  };
}
