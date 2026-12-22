-- NULL lets the client choose a language from the browser preferences.
ALTER TABLE users ADD COLUMN interface_language TEXT
    CHECK (interface_language IS NULL OR interface_language IN ('en', 'uk'));
