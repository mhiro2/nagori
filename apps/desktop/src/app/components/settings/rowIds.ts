// Ids a Settings row hands to its control so the control can point back at
// the row's label and description (`aria-labelledby` / `aria-describedby`).
export type SettingsRowIds = {
  labelId: string;
  descriptionId: string | undefined;
};
