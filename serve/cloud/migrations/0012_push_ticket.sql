-- The push relay ticket (audience "kith-cloud") a phone hands the cloud so it can be told of a new person-chat message.
-- NULL = no push: an app from before this, a web or desktop device, or a phone that turned notifications off.
ALTER TABLE devices ADD COLUMN push_ticket TEXT;
