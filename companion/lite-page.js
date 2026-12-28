// Video dan audio hanya diputar setelah pengguna menyentuh halaman.
addEventListener("play", ({ target }) => {
  if (target instanceof HTMLMediaElement && !navigator.userActivation.hasBeenActive) target.pause();
}, true);
