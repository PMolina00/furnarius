-- Last exit code reported by Docker for the server's container (NULL while running, before the first exit, or
-- for servers created before exit codes were tracked). Written by the Docker event synchronisation.
ALTER TABLE servers ADD COLUMN exit_code INTEGER;
