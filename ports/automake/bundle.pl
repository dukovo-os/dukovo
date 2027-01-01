
# The bundle's folder, from where this script is: it is in /applications
# or in a person's own applications folder.
use File::Basename ();
my $bundle;
BEGIN { $bundle = File::Basename::dirname (__FILE__) . '/..'; }
