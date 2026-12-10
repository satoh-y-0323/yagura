-- A room halted by the retired consecutive-post rule runs again: the halt is
-- lifted, while needs_user stays because it cannot be told apart from an @user
-- request. Re-applying changes nothing, as no such row remains.
UPDATE chat_room SET halted_reason = NULL, halted_at_ms = NULL WHERE halted_reason = 'monologue';
