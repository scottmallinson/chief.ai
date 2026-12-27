import { SettingsSection } from '@/components/settings/SettingsSection';
import { Chip } from '@/components/ui/chip';

/** Where the work log and the tokens are kept. */
export function LocalData() {
  return (
    <SettingsSection
      title="Local data"
      description="Your work log and integration tokens live in a SQLite file inside this app's config directory. Nothing is synchronised anywhere."
      state={
        <Chip tone="verified" dot>
          On this machine
        </Chip>
      }
    />
  );
}
