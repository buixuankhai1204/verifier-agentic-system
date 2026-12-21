import { PreferencesSection } from './PreferencesForm';
import { Repositories } from './Repositories';
import { Tokens } from './Tokens';
import './settings.css';

export function SettingsScreen() {
  return (
    <div className="settings">
      <Tokens />
      <Repositories />
      <PreferencesSection />
    </div>
  );
}
