
# The bundle's folder, from where this script is, by whatever link it was
# run: it is in /applications or in a person's own applications folder.
use Cwd ();
use File::Basename ();
my $bundle;
BEGIN { $bundle = File::Basename::dirname (Cwd::realpath (__FILE__)) . '/..'; }
