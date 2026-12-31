-- Which installation this is, for the one place that has to tell two of them
-- apart: a browser keeps cookies by the machine's name and not by the port, so
-- a demo beside the real one on a single machine shared its session cookie, and
-- signing in to either signed the person out of the other (ADR 0042).
ALTER TABLE settings ADD COLUMN installation uuid NOT NULL DEFAULT gen_random_uuid();
