import { render } from 'preact';
import '@shared/theme.css';
import './studio.css';
import './replay.css';
import { StudioApp } from './StudioApp';

const root = document.getElementById('root');
if (root) {
  render(<StudioApp />, root);
}
