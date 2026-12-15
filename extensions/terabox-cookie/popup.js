const COOKIE_DOMAINS = [
  "terabox.com",
  "terabox.app",
  "nephobox.com",
  "1024tera.com",
  "4funbox.com",
  "mirrobox.com",
  "momerybox.com",
  "tibibox.com",
  "teraboxshare.com",
];

const summaryEl = document.getElementById("summary");
const statusEl = document.getElementById("status");
const fullBtn = document.getElementById("copy-full");
const ndusBtn = document.getElementById("copy-ndus");

let current = {
  cookies: [],
  ndus: null,
  total: 0,
};

function setStatus(text, kind = "") {
  statusEl.textContent = text;
  statusEl.className = kind;
}

async function copyText(text) {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch (_err) {
    // Fallback for browsers/popup contexts where the async clipboard API
    // is not available.
    const area = document.createElement("textarea");
    area.value = text;
    area.style.position = "fixed";
    area.style.opacity = "0";
    document.body.appendChild(area);
    area.focus();
    area.select();
    let ok = false;
    try {
      ok = document.execCommand("copy");
    } catch (_copyErr) {
      ok = false;
    }
    area.remove();
    return ok;
  }
}

async function collectCookies() {
  const byName = new Map();
  const seen = new Set();
  let total = 0;

  for (const domain of COOKIE_DOMAINS) {
    let list = [];
    try {
      list = await chrome.cookies.getAll({ domain });
    } catch (_err) {
      list = [];
    }
    // Prefer cookies on the root path when the same name exists more than once.
    list.sort((a, b) => {
      const ar = a.path === "/" ? 0 : 1;
      const br = b.path === "/" ? 0 : 1;
      return ar - br;
    });
    for (const cookie of list) {
      total += 1;
      const key = `${cookie.domain}|${cookie.path}|${cookie.name}`;
      if (seen.has(key)) continue;
      seen.add(key);
      const existing = byName.get(cookie.name);
      if (!existing || (!existing.value && cookie.value)) {
        byName.set(cookie.name, cookie);
      }
    }
  }

  const cookies = [...byName.values()];
  const ndus = cookies.find(
    (cookie) => cookie.name === "ndus" && cookie.value
  );
  return { cookies, ndus: ndus || null, total };
}

async function refresh() {
  try {
    current = await collectCookies();
  } catch (err) {
    summaryEl.textContent = `Erro ao ler os cookies: ${err}`;
    summaryEl.className = "summary error";
    fullBtn.disabled = true;
    ndusBtn.disabled = true;
    return;
  }

  const count = current.cookies.length;
  if (count === 0) {
    summaryEl.textContent =
      "Nenhuma sessão TeraBox encontrada neste browser.";
    summaryEl.className = "summary warn";
  } else if (current.ndus) {
    summaryEl.textContent = `Sessão encontrada: ndus presente (${count} cookie(s)).`;
    summaryEl.className = "summary ok";
  } else {
    summaryEl.textContent = `Foram encontrados ${count} cookie(s), mas falta o cookie ndus. Confirma que iniciaste sessão em terabox.com.`;
    summaryEl.className = "summary warn";
  }

  fullBtn.disabled = count === 0;
  ndusBtn.disabled = !current.ndus;
}

fullBtn.addEventListener("click", async () => {
  if (current.cookies.length === 0) {
    await refresh();
    if (current.cookies.length === 0) {
      setStatus(
        "Nenhum cookie para copiar. Inicia sessão em terabox.com e tenta novamente.",
        "error"
      );
      return;
    }
  }

  const header = current.cookies
    .map((cookie) => `${cookie.name}=${cookie.value}`)
    .join("; ");
  const ok = await copyText(header);
  if (!ok) {
    setStatus("Não foi possível copiar para a área de transferência.", "error");
    return;
  }

  if (current.ndus) {
    setStatus(
      `Cookie completo copiado (${current.cookies.length} nome(s)).\nCola no campo Cookie do Rdrive ou no rclone config create.`,
      ""
    );
  } else {
    setStatus(
      "Cookie copiado, mas o cookie ndus não foi encontrado. A sessão pode não estar completa.",
      "warn"
    );
  }
});

ndusBtn.addEventListener("click", async () => {
  if (!current.ndus) {
    await refresh();
  }
  if (!current.ndus) {
    setStatus(
      "Cookie 'ndus' não encontrado. Confirma que tens sessão iniciada em terabox.com.",
      "error"
    );
    return;
  }
  const ok = await copyText(current.ndus.value);
  if (!ok) {
    setStatus("Não foi possível copiar para a área de transferência.", "error");
    return;
  }
  setStatus(
    "Valor ndus copiado.\nCola no campo Cookie do Rdrive ou no rclone config create.",
    ""
  );
});

refresh();
