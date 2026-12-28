// Permintaan ke host ini dijawab kode Rust di dalam proses browser dan tidak
// pernah keluar ke jaringan. Hanya ekstensi ini yang dilayani.
const BASE = "https://broswer.internal";

export async function call(path, body = {}) {
  const response = await fetch(`${BASE}/${path}`, { method: "POST", body: JSON.stringify(body) });
  const result = await response.json();
  if (!response.ok) throw new Error(result.error);
  return result;
}
