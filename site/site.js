// Offers the install that fits this computer. Without this script the page
// shows the macOS command, and every system further down.
const agent = navigator.userAgent;
const touch = /iPhone|iPad|Android/.test(agent) || (/Mac/.test(agent) && navigator.maxTouchPoints > 1);
document.documentElement.dataset.os = touch
  ? 'other'
  : /Mac/.test(agent) ? 'mac' : /Windows/.test(agent) ? 'windows' : /Linux/.test(agent) ? 'linux' : 'other';

for (const button of document.querySelectorAll('[data-copy]')) {
  const label = button.textContent;
  button.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(button.previousElementSibling.textContent);
      button.textContent = button.dataset.copy;
      setTimeout(() => (button.textContent = label), 1600);
    } catch {
      getSelection().selectAllChildren(button.previousElementSibling);
    }
  });
}

// The tags can be searched the way the app searches: any part, in either kana.
const plain = (text) =>
  text.normalize('NFKC').toLowerCase().replace(/[ァ-ヶ]/g, (kana) => String.fromCharCode(kana.charCodeAt(0) - 0x60));
const tags = document.querySelector('.tags');
const box = document.querySelector('.try');
const field = box.querySelector('input');
const answer = box.querySelector('output');
const find = () => {
  const wanted = plain(field.value.trim());
  let found = 0;
  for (const tag of tags.children) {
    // Narrow screens hang fewer tags; one that is not shown is not found.
    const hit = wanted !== '' && tag.getClientRects().length > 0 && plain(tag.dataset.text).includes(wanted);
    tag.classList.toggle('hit', hit);
    if (hit) found += 1;
  }
  tags.classList.toggle('searching', wanted !== '');
  const { none, one, many } = answer.dataset;
  answer.textContent = wanted === '' ? '' : found === 0 ? none : found === 1 ? one : many.replace('{n}', found);
};
field.addEventListener('input', find);
addEventListener('resize', find);
for (const chip of box.querySelectorAll('.chips button'))
  chip.addEventListener('click', () => {
    field.value = chip.textContent;
    find();
  });
box.hidden = false;

// Demos play while they are on screen, unless the visitor stopped them or asks
// for less motion.
const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
const watch = new IntersectionObserver((entries) => {
  for (const { target, intersectionRatio } of entries) {
    if (intersectionRatio < 0.4) target.pause();
    else if (!target.dataset.stopped) target.play().catch(() => {});
  }
}, { threshold: 0.4 });
for (const video of document.querySelectorAll('.screen video')) {
  const button = video.parentElement.querySelector('button');
  const show = () => (button.textContent = video.paused ? button.dataset.play : button.dataset.pause);
  if (still) video.dataset.stopped = 'yes';
  button.hidden = false;
  button.addEventListener('click', () => {
    if (video.paused) {
      delete video.dataset.stopped;
      video.play();
    } else {
      video.dataset.stopped = 'yes';
      video.pause();
    }
  });
  video.addEventListener('play', show);
  video.addEventListener('pause', show);
  show();
  watch.observe(video);
}
