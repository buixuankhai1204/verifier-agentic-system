import { PreferencesSection } from './PreferencesForm';
import { Providers } from './Providers';
import { Repositories } from './Repositories';
import { ScanControl } from './ScanControl';
import { Tokens } from './Tokens';
import './settings.css';

export function SettingsScreen() {
  return (
    <div className="settings">
      <Providers />
      <Tokens />
      <Repositories />
      <PreferencesSection />
      <ScanControl />
    </div>
  );
}
