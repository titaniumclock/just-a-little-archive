import { fetchJson } from '/shared/archive.js';

function drawSaranghaeyoThumb(canvas) {
  const ctx = canvas?.getContext?.('2d');
  if (!ctx) return;
  ctx.imageSmoothingEnabled = false;
  // Ocean sky + sea floor
  ctx.fillStyle = '#38bdf8';
  ctx.fillRect(0, 0, 160, 72);
  ctx.fillStyle = '#e7d5a8';
  ctx.fillRect(0, 72, 160, 28);
  // Pineapple house
  ctx.fillStyle = '#ea8c1e';
  ctx.fillRect(94, 24, 42, 48);
  ctx.fillStyle = '#2d9d47';
  ctx.fillRect(102, 12, 26, 12);
  ctx.fillStyle = '#3b82f6';
  ctx.fillRect(108, 42, 14, 30);
  // Patrick silhouette holding chocolate
  ctx.fillStyle = '#f48fb1';
  ctx.fillRect(36, 40, 20, 26);
  ctx.fillRect(42, 28, 8, 12);
  ctx.fillStyle = '#84cc16';
  ctx.fillRect(36, 62, 20, 10);
  // Chocolate bar
  ctx.fillStyle = '#6e3b1e';
  ctx.fillRect(58, 46, 12, 14);
  ctx.fillStyle = '#f4c430';
  ctx.fillRect(58, 53, 12, 7);
}

function drawMazeThumb(canvas) {
  const ctx = canvas?.getContext?.('2d');
  if (!ctx) return;
  ctx.imageSmoothingEnabled = false;
  ctx.fillStyle = '#0f172a';
  ctx.fillRect(0, 0, 160, 100);
  // Crisp classic maze walls
  ctx.strokeStyle = '#3b82f6';
  ctx.lineWidth = 4;
  ctx.strokeRect(10, 10, 140, 80);
  ctx.strokeRect(30, 26, 36, 18);
  ctx.strokeRect(94, 26, 36, 18);
  ctx.strokeRect(56, 56, 48, 18);
  // Dots & power pellet
  ctx.fillStyle = '#fde68a';
  for (let x = 22; x <= 138; x += 14) {
    ctx.fillRect(x, 48, 3, 3);
  }
  ctx.beginPath();
  ctx.arc(22, 22, 4.5, 0, Math.PI * 2);
  ctx.fill();
  // Choco Pac chomper
  ctx.fillStyle = '#facc15';
  ctx.beginPath();
  ctx.moveTo(46, 50);
  ctx.arc(46, 50, 9, 0.25 * Math.PI, 1.75 * Math.PI);
  ctx.closePath();
  ctx.fill();
  // Ghosts
  const ghosts = [
    [98, 42, '#ef4444'],
    [118, 42, '#f472b6'],
    [136, 42, '#38bdf8'],
  ];
  for (const [gx, gy, col] of ghosts) {
    ctx.fillStyle = col;
    ctx.fillRect(gx - 6, gy, 12, 12);
    ctx.fillStyle = '#ffffff';
    ctx.fillRect(gx - 4, gy + 3, 3, 3);
    ctx.fillRect(gx + 1, gy + 3, 3, 3);
  }
}

function drawBlockheadsThumb(canvas) {
  const ctx = canvas?.getContext?.('2d');
  if (!ctx) return;
  ctx.imageSmoothingEnabled = false;
  // Morning sky + distant mountains + sun
  const sky = ctx.createLinearGradient(0, 0, 0, 68);
  sky.addColorStop(0, '#3b82d6');
  sky.addColorStop(1, '#a9d6f5');
  ctx.fillStyle = sky;
  ctx.fillRect(0, 0, 160, 100);
  ctx.fillStyle = '#fef08a';
  ctx.fillRect(132, 10, 14, 14);

  // Floating sky island with gem tree canopy
  ctx.fillStyle = '#765031';
  ctx.fillRect(14, 16, 26, 6);
  ctx.fillStyle = '#5eb64a';
  ctx.fillRect(14, 14, 26, 3);
  ctx.fillStyle = '#7e542f';
  ctx.fillRect(25, 8, 4, 7);
  ctx.fillStyle = '#38bdf8';
  ctx.fillRect(20, 4, 14, 6);
  ctx.fillStyle = '#a855f7';
  ctx.fillRect(23, 5, 3, 3);

  // Parallax mountain silhouette
  ctx.fillStyle = '#6f9ec4';
  ctx.beginPath();
  ctx.moveTo(0, 62);
  ctx.lineTo(36, 36);
  ctx.lineTo(74, 54);
  ctx.lineTo(116, 32);
  ctx.lineTo(160, 56);
  ctx.lineTo(160, 68);
  ctx.lineTo(0, 68);
  ctx.closePath();
  ctx.fill();

  // 2.5D Grass, dirt, stone terrain & right-side ocean cove
  for (let x = 0; x < 10; x += 1) {
    const px = x * 16;
    if (x >= 8) {
      ctx.fillStyle = '#2b7cc4';
      ctx.fillRect(px, 64, 16, 20);
      ctx.fillStyle = '#7dd3fc';
      ctx.fillRect(px, 64, 16, 3);
      ctx.fillStyle = '#d4b47c';
      ctx.fillRect(px, 84, 16, 16);
    } else {
      ctx.fillStyle = '#5eb64a';
      ctx.fillRect(px + 2, 60, 16, 4);
      ctx.fillStyle = '#479438';
      ctx.fillRect(px, 64, 16, 4);
      ctx.fillStyle = '#765031';
      ctx.fillRect(px, 68, 16, 16);
      ctx.fillStyle = '#7a8088';
      ctx.fillRect(px, 84, 16, 16);
    }
  }

  // Steel rail on surface & copper/gold/diamond veins underground
  ctx.fillStyle = '#cbd5e1';
  ctx.fillRect(8, 62, 54, 2);
  ctx.fillStyle = '#d97736';
  ctx.fillRect(18, 88, 6, 5);
  ctx.fillStyle = '#eab308';
  ctx.fillRect(62, 90, 6, 5);
  ctx.fillStyle = '#38bdf8';
  ctx.fillRect(102, 87, 5, 5);

  // Apple tree on left
  ctx.fillStyle = '#7e542f';
  ctx.fillRect(16, 40, 6, 22);
  ctx.fillStyle = '#3c8630';
  ctx.fillRect(8, 28, 22, 15);
  ctx.fillStyle = '#dc2626';
  ctx.fillRect(12, 33, 3, 3);
  ctx.fillRect(22, 36, 3, 3);

  // Glowing Spawn Portal
  ctx.fillStyle = '#7c8290';
  ctx.fillRect(64, 42, 18, 22);
  ctx.fillStyle = '#7c3aed';
  ctx.fillRect(67, 45, 12, 18);
  ctx.fillStyle = '#7dd3fc';
  ctx.fillRect(70, 48, 6, 12);

  // Ground Blockhead
  ctx.fillStyle = '#2563eb';
  ctx.fillRect(92, 49, 9, 10);
  ctx.fillStyle = '#f3c59b';
  ctx.fillRect(92, 40, 9, 9);
  ctx.fillStyle = '#4b311e';
  ctx.fillRect(92, 40, 9, 3);
  ctx.fillStyle = '#3f4756';
  ctx.fillRect(93, 59, 3, 5);
  ctx.fillRect(97, 59, 3, 5);

  // Flying Jetpack Blockhead
  ctx.fillStyle = '#475569';
  ctx.fillRect(106, 28, 12, 5);
  ctx.fillStyle = '#f97316';
  ctx.fillRect(109, 34, 6, 5);
  ctx.fillStyle = '#15803d';
  ctx.fillRect(109, 25, 6, 8);
  ctx.fillStyle = '#f3c59b';
  ctx.fillRect(109, 18, 6, 7);
}

async function loadSummary() {
  const onlinePill = document.getElementById('hubOnline');
  const onlineText = document.getElementById('hubOnlineText');
  const tickerList = document.getElementById('hubTickerList');

  try {
    const data = await fetchJson('/api/hub/summary');
    if (onlinePill && onlineText) {
      onlinePill.classList.remove('offline');
      onlineText.textContent = `실시간 ${data.onlineCount || 0}명 접속`;
    }

    for (const g of data.games || []) {
      const el = document.getElementById(`meta-${g.gameId}`);
      if (!el) continue;
      if (g.topScore !== null && g.topScore !== undefined) {
        const scoreStr = Number(g.topScore).toLocaleString('ko-KR');
        el.textContent = `1위 ${g.topNickname} · ${scoreStr}점 · 총 ${g.totalEntries}기록`;
      } else {
        el.textContent = '아직 기록 없음 · 첫 1위에 도전하세요';
      }
    }

    if (tickerList && Array.isArray(data.recentEvents) && data.recentEvents.length > 0) {
      tickerList.innerHTML = '';
      for (const ev of data.recentEvents.slice(0, 8)) {
        const li = document.createElement('li');
        li.className = `ticker-item ${ev.kind || 'rank'}`;
        li.textContent = ev.message;
        tickerList.appendChild(li);
      }
    }
  } catch {
    if (onlineText) onlineText.textContent = '오프라인 모드';
  }
}

drawSaranghaeyoThumb(document.getElementById('thumbSaranghaeyo'));
drawMazeThumb(document.getElementById('thumbMaze'));
drawBlockheadsThumb(document.getElementById('thumbBlockheads'));
loadSummary();
