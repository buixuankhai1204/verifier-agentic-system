import { LessonsScreen } from './lessons/LessonsScreen';
import { Reviews } from './reviews/Reviews';
import { SettingsScreen } from './settings/SettingsScreen';

export function App() {
  return (
    <main>
      <h1>Jarvis</h1>
      <Reviews />
      <SettingsScreen />
      <LessonsScreen />
    </main>
  );
}
