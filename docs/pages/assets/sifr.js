// A scene in a guide plays while it is on screen, and a click or Space
// holds it. In the gallery the picture rests until it is pointed at,
// tapped or reached with Tab. People who ask for less motion get the
// browser's own controls and nothing plays by itself.
(() => {
  const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const play = (video) => void video.play().catch(() => {});
  const held = new WeakSet();
  const watch = new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) {
      if (!isIntersecting) target.pause();
      else if (!held.has(target)) play(target);
    }
  }, { threshold: 0.4 });

  const set = (video, inGallery) => {
    if (video.dataset.set) return;
    video.dataset.set = 'yes';
    video.controls = false;
    video.tabIndex = 0;
    const toggle = () => {
      if (video.paused) { held.delete(video); play(video); } else { held.add(video); video.pause(); }
    };
    video.addEventListener('keydown', (e) => {
      if (e.key !== ' ' && e.key !== 'Enter') return;
      e.preventDefault();
      toggle();
    });
    if (!inGallery) {
      video.title = 'Click to pause or play';
      video.addEventListener('click', toggle);
      return;
    }
    const rest = () => { video.pause(); video.load(); };
    video.addEventListener('pointerenter', (e) => { if (e.pointerType === 'mouse') play(video); });
    video.addEventListener('pointerleave', (e) => { if (e.pointerType === 'mouse') rest(); });
    video.addEventListener('click', (e) => { if (e.pointerType !== 'mouse') toggle(); });
    video.addEventListener('blur', rest);
  };

  const start = () => {
    watch.disconnect();
    if (still) return;
    document.querySelectorAll('video.scene').forEach((video) => {
      const inGallery = Boolean(video.closest('.cards'));
      set(video, inGallery);
      if (!inGallery) watch.observe(video);
    });
  };
  // The site changes pages without a reload: look again each time.
  if (window.document$) window.document$.subscribe(start);
  else if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start);
  else start();
})();
