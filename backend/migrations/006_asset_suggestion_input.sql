ALTER TABLE asset_suggestions ADD COLUMN instruction TEXT;
CREATE INDEX asset_suggestions_queue ON asset_suggestions (id) WHERE state = 'queued';
CREATE INDEX assistant_messages_queue ON messages (id) WHERE role = 'assistant' AND status = 'queued';
