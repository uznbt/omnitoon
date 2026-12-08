import { useEffect, useState } from 'react';

function isLightTheme() {
  return (
    document.documentElement.classList.contains('light') ||
    localStorage.getItem('komiku-theme') === 'light'
  );
}

export default function MascotArt({ className = '', loading = 'lazy' }) {
  const [light, setLight] = useState(isLightTheme);

  useEffect(() => {
    const root = document.documentElement;
    const sync = () => setLight(root.classList.contains('light'));
    const observer = new MutationObserver(sync);
    observer.observe(root, { attributes: true, attributeFilter: ['class'] });
    return () => observer.disconnect();
  }, []);

  return (
    <img
      className={className ? `mascot-art ${className}` : 'mascot-art'}
      src={light ? '/omnitoon-mascot-people-light.webp' : '/omnitoon-mascot-people-dark.webp'}
      alt=""
      width="760"
      height="821"
      loading={loading}
      decoding="async"
    />
  );
}
