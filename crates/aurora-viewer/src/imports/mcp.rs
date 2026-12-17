use super::*;

impl Imports {
    pub fn open_path(&mut self, path: PathBuf, choice: Choice, jobs: &crate::scene::jobs::Jobs, ctx: &egui::Context) -> bool {
        if self.busy() || self.pending_files.is_some() || self.confirm {
            return false;
        }
        let request = Uuid::new_v4();
        self.pending_files = Some(request);
        self.pending_file_choice = Some(choice);
        self.open(choice);
        for entry in &mut self.entries {
            entry.selected = false;
        }
        let prefs = self.load_preferences.clone();
        let options = prefs.texture();
        let sound_limit = self.sound_limit;
        let filters = self.type_filters;
        let tx = self.tx.clone();
        let wake = ctx.clone();
        jobs.execute(move || {
            let entries = files::load_paths(vec![path], choice, options, sound_limit, &prefs, false, filters);
            let _ = tx.send(Worker::Loaded(request, entries));
            wake.request_repaint();
        });
        true
    }
}
