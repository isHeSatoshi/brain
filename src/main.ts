import './style.css';

if ((window as { __BRAIN_VIEW?: string }).__BRAIN_VIEW === 'settings') import('./settings');
else import('./hud');
