// Menandai tab yang berisi isian supaya tidak dilepas dari RAM. Hanya fakta
// bahwa ada isian yang dikirim, bukan isinya.
addEventListener("input", function mark(event) {
  if (!event.isTrusted) return;
  removeEventListener("input", mark, true);
  chrome.runtime.sendMessage("dirty");
}, true);
