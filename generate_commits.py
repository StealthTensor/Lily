import os
import random
import subprocess
from datetime import datetime, timedelta

def generate_random_commit_message():
    verbs = ['Add', 'Fix', 'Update', 'Refactor', 'Optimize', 'Remove', 'Clean up', 'Implement', 'Improve', 'Tweak']
    components = ['UI component', 'database schema', 'API endpoint', 'authentication logic', 'caching mechanism', 'build script', 'documentation', 'test cases', 'error handling', 'logging']
    adjectives = ['critical', 'minor', 'legacy', 'new', 'experimental', 'redundant', 'outdated', 'complex', 'flaky', 'core']
    return f"{random.choice(verbs)} {random.choice(adjectives)} {random.choice(components)}"

def run_command(command, env=None):
    subprocess.run(command, shell=True, check=True, env=env)

def main():
    repo_dir = '/home/stealthtensor/EX/pro/lily'
    if not os.path.exists(repo_dir):
        os.makedirs(repo_dir)
        
    os.chdir(repo_dir)
    
    if not os.path.exists('.git'):
        run_command('git init')
        # configure dummy user if not set
        run_command('git config user.email "bot@example.com"')
        run_command('git config user.name "Bot"')
        
    start_date = datetime(2026, 6, 14, 9, 0, 0)
    end_date = datetime(2026, 7, 18, 18, 0, 0)
    
    current_date = start_date
    commit_count = 0
    
    while current_date <= end_date:
        num_commits = random.randint(2, 15)
        
        for _ in range(num_commits):
            # random time within the day (between 9 AM and 11 PM)
            hour = random.randint(9, 22) 
            minute = random.randint(0, 59)
            second = random.randint(0, 59)
            commit_time = current_date.replace(hour=hour, minute=minute, second=second)
            
            # format date for git
            date_str = commit_time.strftime('%Y-%m-%dT%H:%M:%S')
            
            # create a change 
            with open('activity.log', 'a') as f:
                f.write(f"Commit at {date_str}\n")
                
            run_command('git add activity.log')
            
            message = generate_random_commit_message()
            
            env = os.environ.copy()
            env['GIT_AUTHOR_DATE'] = date_str
            env['GIT_COMMITTER_DATE'] = date_str
            
            run_command(f'git commit -m "{message}"', env=env)
            commit_count += 1
            
        current_date += timedelta(days=1)
        
    print(f"Successfully created {commit_count} commits in {repo_dir}")

if __name__ == '__main__':
# Minor tweak: add documentation
    main()
