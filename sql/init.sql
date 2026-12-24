-- Simul8:Mobile schema - the GSM modem, SMSC and SMS aggregator simulator
-- (design reference: design/sentin8-simul8-simulators-design.md 2.1
-- COMM-1..3, this file is the SQL truth for it).
--
-- Schema `mobile`, database `simul8`, role `simul8_mobile_service`
-- (bypass_rls: false). Every tenant table carries ENABLE + FORCE ROW LEVEL
-- SECURITY with the platform tenant predicate.

CREATE SCHEMA IF NOT EXISTS mobile;

-- The simulator registry rows this family owns.
CREATE TABLE IF NOT EXISTS mobile.simulators (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    env_id          uuid NOT NULL,
    family          text NOT NULL DEFAULT 'mobile',
    simulator       text NOT NULL,
    enabled         boolean NOT NULL DEFAULT false,
    active_scenario text,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    UNIQUE (env_id, simulator)
);

-- Deterministic scenario scripts.
CREATE TABLE IF NOT EXISTS mobile.scenarios (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    env_id          uuid NOT NULL,
    family          text NOT NULL DEFAULT 'mobile',
    simulator       text NOT NULL,
    name            text NOT NULL,
    description     text NOT NULL DEFAULT '',
    script          jsonb NOT NULL DEFAULT '{}',
    active          boolean NOT NULL DEFAULT false,
    activated_at    timestamptz,
    created_at      timestamptz NOT NULL DEFAULT now(),
    UNIQUE (env_id, simulator, name)
);

-- The recorded interaction log (the message log).
CREATE TABLE IF NOT EXISTS mobile.runs (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    env_id          uuid NOT NULL,
    simulator       text NOT NULL,
    scenario        text,
    request         jsonb NOT NULL DEFAULT '{}',
    response        jsonb NOT NULL DEFAULT '{}',
    outcome         text NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS idx_mobile_runs_env_created
    ON mobile.runs (env_id, created_at DESC);

-- The seeded synthetic world: modems (SIMs), phone numbers, SMSC settings.
CREATE TABLE IF NOT EXISTS mobile.seeds (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    env_id          uuid NOT NULL,
    kind            text NOT NULL,
    row             jsonb NOT NULL DEFAULT '{}',
    created_at      timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS idx_mobile_seeds_env_kind
    ON mobile.seeds (env_id, kind);

-- Producer tables (DBX outbox, audit journal).
CREATE TABLE IF NOT EXISTS mobile.outbox (
    id                  uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    env_id              uuid NOT NULL,
    event_type          text NOT NULL,
    stream_family       text NOT NULL,
    payload             jsonb NOT NULL,
    publisher_id_token  text,
    publisher_subject   text,
    relayed             boolean NOT NULL DEFAULT false,
    relayed_at          timestamptz,
    relay_attempts      int NOT NULL DEFAULT 0,
    next_retry_at       timestamptz,
    created_at          timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS idx_mobile_outbox_unrelayed
    ON mobile.outbox (created_at) WHERE relayed = false;

CREATE TABLE IF NOT EXISTS mobile.audit_journal (
    id                   uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    env_id               uuid NOT NULL,
    action               text NOT NULL,
    target_resource_type text,
    target_resource_id   text,
    actor_user_id        text,
    actor_subject_type   text,
    severity             text NOT NULL DEFAULT 'info',
    correlation_id       text,
    before_state         jsonb,
    after_state          jsonb,
    details              jsonb,
    pushed               boolean NOT NULL DEFAULT false,
    pushed_at            timestamptz,
    created_at           timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS idx_mobile_audit_journal_unpushed
    ON mobile.audit_journal (created_at) WHERE pushed = false;

DO $$
DECLARE t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['simulators', 'scenarios', 'runs', 'seeds'] LOOP
        EXECUTE format('ALTER TABLE mobile.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE mobile.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('DROP POLICY IF EXISTS %I_dml ON mobile.%I', t, t);
        EXECUTE format(
            'CREATE POLICY %I_dml ON mobile.%I '
            'USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id()) '
            'WITH CHECK (sentin8_context_initialized() AND env_id = sentin8_current_env_id())',
            t, t);
    END LOOP;
END $$;

ALTER TABLE mobile.outbox ENABLE ROW LEVEL SECURITY;
ALTER TABLE mobile.outbox FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS outbox_select ON mobile.outbox;
CREATE POLICY outbox_select ON mobile.outbox FOR SELECT
    USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id());
DROP POLICY IF EXISTS outbox_insert ON mobile.outbox;
CREATE POLICY outbox_insert ON mobile.outbox FOR INSERT
    WITH CHECK (sentin8_context_initialized() AND env_id = sentin8_current_env_id());
DROP POLICY IF EXISTS outbox_update ON mobile.outbox;
CREATE POLICY outbox_update ON mobile.outbox FOR UPDATE
    USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id())
    WITH CHECK (sentin8_context_initialized() AND env_id = sentin8_current_env_id());

ALTER TABLE mobile.audit_journal ENABLE ROW LEVEL SECURITY;
ALTER TABLE mobile.audit_journal FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS audit_journal_dml ON mobile.audit_journal;
CREATE POLICY audit_journal_dml ON mobile.audit_journal
    USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id())
    WITH CHECK (sentin8_context_initialized() AND env_id = sentin8_current_env_id());

CREATE OR REPLACE FUNCTION mobile.mobile_notify_outbox() RETURNS TRIGGER
LANGUAGE plpgsql AS $fn$
BEGIN
    PERFORM pg_notify('mobile_outbox_changed', NEW.id::text);
    RETURN NEW;
END;
$fn$;

DROP TRIGGER IF EXISTS mobile_outbox_notify ON mobile.outbox;
CREATE TRIGGER mobile_outbox_notify AFTER INSERT ON mobile.outbox
    FOR EACH ROW EXECUTE FUNCTION mobile.mobile_notify_outbox();

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'simul8_mobile_service') THEN
        EXECUTE 'ALTER ROLE simul8_mobile_service SET search_path = mobile, simul8, public';
        EXECUTE 'GRANT USAGE ON SCHEMA mobile TO simul8_mobile_service';
        EXECUTE 'GRANT SELECT, INSERT, UPDATE, DELETE ON '
             || 'mobile.simulators, mobile.scenarios, mobile.runs, mobile.seeds, '
             || 'mobile.outbox '
             || 'TO simul8_mobile_service';
        EXECUTE 'GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA mobile TO simul8_mobile_service';
        EXECUTE 'GRANT SELECT, INSERT ON mobile.audit_journal TO simul8_mobile_service';
        EXECUTE 'GRANT UPDATE (pushed, pushed_at) ON mobile.audit_journal TO simul8_mobile_service';
    END IF;
END $$;
