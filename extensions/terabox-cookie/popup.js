const statusEl = document.getElementById("status");

function setStatus(text, isError = false) {
  statusEl.textContent = text;
  statusEl.className = isError ? "error" : "";
}

async function collectCookies() {
  const domains = ["terabox.com", "terabox.app", "nephobox.com"];
  const seen = new Set();
  const cookies = [];
  for (const domain of domains) {
    let list = [];
    try {
      list = await chrome.cookies.getAll({ domain });
    } catch (_err) {
      list = [];
    }
    for (const c of list) {
      const key = `${c.domain}|${c.path}|${c.name}`;
      if (seen.has(key)) continue;
      seen.add(key);
      cookies.push(c);
    }
  }
  return cookies;
}

document.getElementById("copy-full").addEventListener("click", async () => {
  try {
    const cookies = await collectCookies();
    if (cookies.length === 0) {
      setStatus(
        "Nenhum cookie encontrado. Inicia sessão em https://www.terabox.com/main e tenta novamente.",
        true
      );
      return;
    }
    const header = cookies.map((c) => `${c.name}=${c.value}`).join("; ");
    await navigator.clipboard.writeText(header);
    setStatus(
      `Cookie completo copiado (${cookies.length} cookies).\nCola no campo Cookie do Rdrive.`
    );
  } catch (err) {
    setStatus(`Erro ao copiar: ${err}`, true);
  }
});

document.getElementById("copy-ndus").addEventListener("click", async () => {
  try {
    const cookies = await collectCookies();
    const ndus = cookies.find((c) => c.name === "ndus");
    if (!ndus || !ndus.value) {
      setStatus(
        "Cookie 'ndus' não encontrado. Confirma que tens sessão iniciada em terabox.com.",
        true
      );
      return;
    }
    await navigator.clipboard.writeText(ndus.value);
    setStatus("Valor ndus copiado.\nCola no campo Cookie do Rdrive.");
  } catch (err) {
    setStatus(`Erro ao copiar: ${err}`, true);
  }
});
