import { LessonsScreen } from './lessons/LessonsScreen';
import { SettingsScreen } from './settings/SettingsScreen';

export function App() {
  return (
    <main>
      <h1>Jarvis</h1>
      <SettingsScreen />
      <LessonsScreen />
    </main>
  );
}
