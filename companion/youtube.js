// Batas kualitas video YouTube. Berjalan di dunia halaman karena pemutar hanya
// bisa diatur dari sana; `broswerVideoHeight` diisi video-480.js atau video-720.js.
(() => {
  const height = broswerVideoHeight;
  const names = { 480: "large", 720: "hd720" };

  // Pilihan kualitas yang disimpan YouTube sendiri, dibaca saat pemutar dibuat.
  // Berumur pendek, supaya cepat hilang setelah batasnya dimatikan.
  try {
    const now = Date.now();
    const data = JSON.stringify({ quality: height, previousQuality: height });
    localStorage.setItem("yt-player-quality", JSON.stringify({ data, creation: now, expiration: now + 3600000 }));
  } catch {
    // Penyimpanan situs dimatikan pengguna; masih ada pengaturan lewat pemutar.
  }

  // Sekali tiap video, supaya pilihan yang diganti pengguna di tengah jalan tidak ditimpa.
  let done;
  addEventListener("playing", ({ target }) => {
    const player = target.closest?.("#movie_player");
    const id = player?.getVideoData?.()?.video_id;
    if (!id || id === done) return;
    done = id;
    player.setPlaybackQualityRange?.("tiny", names[height]);
  }, true);
})();
