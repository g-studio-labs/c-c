import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import autobackup as a  # noqa: E402


class Touched(unittest.TestCase):
    def tables(self, sql):
        return a.touched_tables(sql)

    def test_update_delete_merge_upsert_alter_rename_and_truncate_count(self):
        sql = """update public.a set x = 1 where y;
delete from public.b where y;
merge into public.c using public.d on c.i = d.i when matched then update set x = 1;
insert into public.e values (1) on conflict do nothing;
alter table public.f add column z int;
alter table public.g rename column p to q;
alter table public.h rename to hh;
truncate public.i;"""
        self.assertEqual(self.tables(sql), [("public", t) for t in "abcefghi"])

    def test_a_plain_insert_a_select_and_a_create_do_not_count(self):
        self.assertEqual(self.tables("insert into public.a values (1); select * from public.b; create table public.c (x int);"), [])

    def test_tables_inside_a_do_block_or_function_body_count(self):
        self.assertEqual(self.tables("do $$ begin update private.z set a = 1 where b; end $$;"), [("private", "z")])
        self.assertEqual(self.tables("create function f() returns void language sql as $$ delete from public.q where true $$;"), [("public", "q")])

    def test_tables_changed_inside_a_with_clause_or_a_body_count(self):
        self.assertEqual(self.tables("with d as (delete from public.q where id > 1 returning *) select count(*) from d;"), [("public", "q")])
        self.assertEqual(self.tables("create function public.f() returns void language sql begin atomic update public.r set a = 1 where b; end;"), [("public", "r")])
        self.assertEqual(self.tables("do $$ declare x record; begin for x in update public.s set a = 1 where b returning 1 loop null; end loop; end $$;"), [("public", "s")])
        self.assertEqual(self.tables("do $$ begin if exists (with d as (delete from public.t where a returning 1) select 1 from d) then null; end if; end $$;"), [("public", "t")])

    def test_an_unqualified_name_is_public_and_a_backup_table_is_never_backed_up(self):
        self.assertEqual(self.tables("update items set a = 1 where b; update dwit_backup.t set a = 1;"), [("public", "items")])

    def test_each_table_is_listed_once(self):
        self.assertEqual(self.tables("update public.a set x = 1 where y; update public.a set x = 2 where y;"), [("public", "a")])

    def test_a_column_rename_is_a_row_change_but_a_view_rename_is_not(self):
        self.assertEqual(self.tables("alter view public.v rename to w;"), [])


class Names(unittest.TestCase):
    def test_a_backup_name_fits_a_postgres_identifier_and_differs_per_table(self):
        long_name = "t" * 80
        name = a.backup_name("20990101000000", "public", long_name)
        self.assertLessEqual(len(name), 63)
        self.assertNotEqual(name, a.backup_name("20990101000000", "other", long_name))
        self.assertNotEqual(a.backup_name("20990101000000", "public", "A"), a.backup_name("20990101000000", "public", "a"))

    def test_quotes_in_a_name_cannot_break_out_of_the_generated_sql(self):
        plan = a.manifest_plan([["public", 'we"ird\'name']], "20990101000000")
        self.assertIn('"we""ird\'\'name"', plan["backup"].replace("'\"", "'\""))
        self.assertNotIn('we"ird', plan["size"].replace('we""ird', ""))

    def test_the_size_query_names_every_table_and_an_empty_list_asks_for_zero(self):
        self.assertIn('"public"."a"', a.size_sql([("public", "a"), ("private", "b")]))
        self.assertIn("array[null]", a.size_sql([]))

    def test_the_stamp_pattern_takes_only_fourteen_digits(self):
        self.assertTrue(a.STAMP.fullmatch("20990101000000"))
        for bad in ("2099", "../../x", "20990101000000x", ""):
            self.assertFalse(a.STAMP.fullmatch(bad))


if __name__ == "__main__":
    unittest.main()
