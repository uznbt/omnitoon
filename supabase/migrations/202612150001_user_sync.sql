-- Omnitoon account sync
-- Jalankan di Supabase SQL Editor atau simpan sebagai migration:
--   supabase db push
--
-- Tabel ini hanya menyimpan data akun pengguna (bookmark, riwayat, chapter
-- terbaca, dan pengaturan). Katalog manga tetap berada di perangkat.

-- ---------------------------------------------------------------------------
-- Profil publik
-- ---------------------------------------------------------------------------
create table if not exists public.profiles (
  id uuid primary key references auth.users (id) on delete cascade,
  username text,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now()
);

alter table public.profiles enable row level security;

drop policy if exists "Profil sendiri bisa dibaca" on public.profiles;
create policy "Profil sendiri bisa dibaca"
  on public.profiles
  for select
  to authenticated
  using (auth.uid() = id);

drop policy if exists "Profil sendiri bisa dibuat" on public.profiles;
create policy "Profil sendiri bisa dibuat"
  on public.profiles
  for insert
  to authenticated
  with check (auth.uid() = id);

drop policy if exists "Profil sendiri bisa diubah" on public.profiles;
create policy "Profil sendiri bisa diubah"
  on public.profiles
  for update
  to authenticated
  using (auth.uid() = id)
  with check (auth.uid() = id);

revoke all on public.profiles from anon;
grant select, insert, update on public.profiles to authenticated;

-- ---------------------------------------------------------------------------
-- Item sync generik
-- ---------------------------------------------------------------------------
create table if not exists public.user_sync_items (
  user_id uuid not null references auth.users (id) on delete cascade,
  collection text not null check (collection in ('bookmarks', 'history', 'read', 'settings')),
  item_key text not null check (char_length(item_key) between 1 and 300),
  payload jsonb,
  deleted_at timestamptz,
  device_id text,
  updated_at timestamptz not null default now(),
  primary key (user_id, collection, item_key)
);

-- Realtime DELETE hanya mengirim primary key secara default. Replica identity
-- penuh membuat payload lama ikut terkirim, sehingga filter collection tetap
-- bekerja saat menerima tombstone.
alter table public.user_sync_items replica identity full;

alter table public.user_sync_items enable row level security;

drop policy if exists "Sync milik sendiri bisa dibaca" on public.user_sync_items;
create policy "Sync milik sendiri bisa dibaca"
  on public.user_sync_items
  for select
  to authenticated
  using (auth.uid() = user_id);

drop policy if exists "Sync milik sendiri bisa ditulis" on public.user_sync_items;
create policy "Sync milik sendiri bisa ditulis"
  on public.user_sync_items
  for insert
  to authenticated
  with check (auth.uid() = user_id);

drop policy if exists "Sync milik sendiri bisa diperbarui" on public.user_sync_items;
create policy "Sync milik sendiri bisa diperbarui"
  on public.user_sync_items
  for update
  to authenticated
  using (auth.uid() = user_id)
  with check (auth.uid() = user_id);

drop policy if exists "Sync milik sendiri bisa dihapus" on public.user_sync_items;
create policy "Sync milik sendiri bisa dihapus"
  on public.user_sync_items
  for delete
  to authenticated
  using (auth.uid() = user_id);

revoke all on public.user_sync_items from anon;
grant select, insert, update, delete on public.user_sync_items to authenticated;

create index if not exists user_sync_items_user_updated_idx
  on public.user_sync_items (user_id, updated_at);

create index if not exists user_sync_items_user_collection_idx
  on public.user_sync_items (user_id, collection);

-- ---------------------------------------------------------------------------
-- updated_at otomatis
-- ---------------------------------------------------------------------------
create or replace function public.set_updated_at()
returns trigger
language plpgsql
security definer
set search_path = public
as $$
begin
  new.updated_at = now();
  return new;
end;
$$;

drop trigger if exists user_sync_items_set_updated_at on public.user_sync_items;
create trigger user_sync_items_set_updated_at
  before update on public.user_sync_items
  for each row execute function public.set_updated_at();

drop trigger if exists profiles_set_updated_at on public.profiles;
create trigger profiles_set_updated_at
  before update on public.profiles
  for each row execute function public.set_updated_at();

-- ---------------------------------------------------------------------------
-- Profil otomatis untuk pengguna baru (termasuk login OTP)
-- ---------------------------------------------------------------------------
create or replace function public.handle_new_user()
returns trigger
language plpgsql
security definer
set search_path = public
as $$
begin
  insert into public.profiles (id, username)
  values (
    new.id,
    coalesce(
      nullif(trim(new.raw_user_meta_data ->> 'username'), ''),
      split_part(coalesce(new.email, 'pembaca'), '@', 1)
    )
  )
  on conflict (id) do nothing;
  return new;
end;
$$;

drop trigger if exists on_auth_user_created on auth.users;
create trigger on_auth_user_created
  after insert on auth.users
  for each row execute function public.handle_new_user();

-- ---------------------------------------------------------------------------
-- Realtime (opsional, tetapi dipakai klien untuk sinkron antarperangkat)
-- ---------------------------------------------------------------------------
do $$
begin
  if exists (select 1 from pg_publication where pubname = 'supabase_realtime') then
    begin
      alter publication supabase_realtime add table public.user_sync_items;
    exception
      when duplicate_object then null;
    end;
  end if;
end;
$$;
